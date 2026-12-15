//! Port of `contrib/tools/pngcp.c`: copy a PNG with png_read_png / png_write_png while exercising every libpng and
//! zlib compression setting (--strategy, --level, --windowBits, --memLevel, --filter, --text-*, --IDAT-size, ...),
//! optionally searching the IDAT compression options (--search) and printing the sizes.
//!
//! The C program's `longjmp`-based error handling (`display_log` at level > APP_FAIL) is the `Err(Jump)` of [`R`];
//! libpng errors arrive here as `Err(PngError)` after the installed handler already ran `display_log` (which recorded
//! the level in `Shared::errlevel`).
// C: contrib/tools/pngcp.c

use png_tools::cutil::*;
use rs_libpng::png::PNG_LIBPNG_VER_STRING;
use rs_libpng::*;
use std::cell::RefCell;
use std::fs::File;
use std::io::{BufReader, BufWriter, Read, Write};
use std::rc::Rc;

// Only the PNG_PNGCP_TIMING_SUPPORTED-less configuration exists in libpng 1.6.59 (the macro is a 1.7 feature), so the
// --time option is not present.

// zlib constants (zlib.h)
const Z_NO_COMPRESSION: i32 = 0;
const Z_BEST_SPEED: i32 = 1;
const Z_BEST_COMPRESSION: i32 = 9;
const Z_DEFAULT_COMPRESSION: i32 = -1;
const Z_FILTERED: i32 = 1;
const Z_HUFFMAN_ONLY: i32 = 2;
const Z_RLE: i32 = 3;
const Z_FIXED: i32 = 4;
const Z_DEFAULT_STRATEGY: i32 = 0;
const MAX_WBITS: i32 = 15;
const MAX_MEM_LEVEL: i32 = 9;

/// error_level
const VERBOSE: i32 = 0;
const INFORMATION: i32 = 1;
const WARNINGS: i32 = 2;
const LIBPNG_WARNING: i32 = 3;
const APP_WARNING: i32 = 4;
const ERRORS: i32 = 5;
const APP_FAIL: i32 = 6;
const LIBPNG_ERROR: i32 = 7;
const LIBPNG_BUG: i32 = 8;
const APP_ERROR: i32 = 9;
const QUIET: i32 = 10;
const USER_ERROR: i32 = 11;
const INTERNAL_ERROR: i32 = 12;
const LEVEL_MASK: u32 = 0xf;

const STRICT: u32 = 0x010;
const LOG: u32 = 0x020;
const CONTINUE: u32 = 0x040;
const SIZES: u32 = 0x080;
const SEARCH: u32 = 0x100;
const NOWRITE: u32 = 0x200;
const IGNORE_INDEX: u32 = 0x400;
const FIX_INDEX: u32 = 0x800;
const OPTION: u32 = 0x8000_0000;
const LIST: u32 = 0x8000_0001;

const MAX_SIZE: usize = usize::MAX;
const SL: usize = 8;

fn result_strict(r: u32) -> bool {
    r & !((1u32 << WARNINGS) - 1) == 0
}
fn result_relaxed(r: u32) -> bool {
    r & !((1u32 << ERRORS) - 1) == 0
}

/// The `longjmp(dp->error_return, level)`; the level itself is in `Shared::errlevel`.
#[derive(Debug, Clone, Copy)]
struct Jump;
type R<T = ()> = std::result::Result<T, Jump>;

// ------------------------------------------------------------------------------------------------------------------
// option tables
// ------------------------------------------------------------------------------------------------------------------

/// A value name; `range_lo`, `range_hi` and `all` are compared by identity in C, here by variant.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Nm {
    Plain(&'static str),
    Lo,
    Hi,
    All,
}
impl Nm {
    fn text(self) -> &'static str {
        match self {
            Nm::Plain(s) => s,
            Nm::Lo => "low",
            Nm::Hi => "high",
            Nm::All => "all",
        }
    }
}
#[derive(Clone, Copy, Debug)]
struct Ve {
    name: Nm,
    value: i32,
}
const fn ve(n: &'static str, v: i32) -> Ve {
    Ve {
        name: Nm::Plain(n),
        value: v,
    }
}
fn range(lo: i32, hi: i32) -> [Ve; 2] {
    [
        Ve {
            name: Nm::Lo,
            value: lo,
        },
        Ve {
            name: Nm::Hi,
            value: hi,
        },
    ]
}
fn all_e() -> Ve {
    Ve {
        name: Nm::All,
        value: 0,
    }
}

fn vl_strategy() -> Vec<Ve> {
    vec![
        ve("huffman", Z_HUFFMAN_ONLY),
        ve("RLE", Z_RLE),
        ve("fixed", Z_FIXED),
        ve("filtered", Z_FILTERED),
        ve("default", Z_DEFAULT_STRATEGY),
        all_e(),
    ]
}
fn vl_window_bits_text() -> Vec<Ve> {
    let mut v = vec![ve("default", MAX_WBITS), ve("minimum", 8)];
    v.extend(range(8, MAX_WBITS));
    v.push(all_e());
    v
}
fn vl_level() -> Vec<Ve> {
    let mut v = vec![
        ve("default", Z_DEFAULT_COMPRESSION),
        ve("none", Z_NO_COMPRESSION),
        ve("speed", Z_BEST_SPEED),
        ve("best", Z_BEST_COMPRESSION),
        ve("0", Z_NO_COMPRESSION),
    ];
    v.extend(range(1, 9));
    v.push(all_e());
    v
}
fn vl_mem_level() -> Vec<Ve> {
    let mut v = vec![
        ve("max", MAX_MEM_LEVEL),
        ve("1", 1),
        ve("default", 8),
        ve("2", 2),
        ve("3", 3),
        ve("4", 4),
        ve("5", 5),
    ];
    v.extend(range(6, MAX_MEM_LEVEL));
    v.push(all_e());
    v
}
fn vl_filter() -> Vec<Ve> {
    vec![
        Ve {
            name: Nm::All,
            value: PNG_ALL_FILTERS as i32,
        },
        ve("off", PNG_NO_FILTERS as i32),
        ve("none", PNG_FILTER_NONE as i32),
        ve("sub", PNG_FILTER_SUB as i32),
        ve("up", PNG_FILTER_UP as i32),
        ve("avg", PNG_FILTER_AVG as i32),
        ve("paeth", PNG_FILTER_PAETH as i32),
    ]
}
fn vl_idat_size() -> Vec<Ve> {
    let mut v = vec![ve("default", 0x7FFF_FFFF), ve("minimal", 1)];
    v.extend(range(1, 0x7FFF_FFFF));
    v
}
fn vl_log_depth() -> Vec<Ve> {
    let mut v = vec![ve("on", 1), ve("off", 0)];
    v.extend(range(0, SL as i32));
    v
}
fn vl_on_off() -> Vec<Ve> {
    vec![ve("on", 1), ve("off", 0)]
}
fn vl_window_bits_idat() -> Vec<Ve> {
    let mut v = vec![ve("default", MAX_WBITS), ve("small", 9)];
    v.extend(range(8, MAX_WBITS));
    v.push(all_e());
    v
}

struct OptionDef {
    name: &'static str,
    opt: u32,
    search: u8,
    values: Vec<Ve>,
}

fn build_options() -> Vec<OptionDef> {
    let mut o: Vec<OptionDef> = Vec::new();
    for (n, v) in [
        ("verbose", VERBOSE as u32),
        ("warnings", WARNINGS as u32),
        ("errors", ERRORS as u32),
        ("quiet", QUIET as u32),
        ("strict", STRICT),
        ("log", LOG),
        ("continue", CONTINUE),
        ("sizes", SIZES),
        ("search", SEARCH),
        ("nowrite", NOWRITE),
        ("ignore-palette-index", IGNORE_INDEX),
        ("fix-palette-index", FIX_INDEX),
    ] {
        o.push(OptionDef {
            name: n,
            opt: v,
            search: 0,
            values: vl_on_off(),
        });
    }
    let mut vlo = |name: &'static str, values: Vec<Ve>, search: u8| {
        o.push(OptionDef {
            name,
            opt: OPTION,
            search,
            values,
        });
    };
    // VLC(strategy): IDAT (searched), [ICC profile: absent before 1.7], zTXt
    vlo("strategy", vl_strategy(), 1);
    vlo("text-strategy", vl_strategy(), 0);
    vlo("windowBits", vl_window_bits_idat(), 1);
    vlo("text-windowBits", vl_window_bits_text(), 0);
    vlo("level", vl_level(), 1);
    vlo("text-level", vl_level(), 0);
    vlo("memLevel", vl_mem_level(), 1);
    vlo("text-memLevel", vl_mem_level(), 0);
    vlo("IDAT-size", vl_idat_size(), 0);
    vlo("log-depth", vl_log_depth(), 0);
    o.push(OptionDef {
        name: "filter",
        opt: LIST,
        search: 0,
        values: vl_filter(),
    });
    o
}

fn cts(ct: u8) -> &'static str {
    match ct {
        PNG_COLOR_TYPE_PALETTE => "P",
        PNG_COLOR_TYPE_GRAY => "G",
        PNG_COLOR_TYPE_GRAY_ALPHA => "GA",
        PNG_COLOR_TYPE_RGB => "RGB",
        PNG_COLOR_TYPE_RGB_ALPHA => "RGBA",
        _ => "INVALID",
    }
}

// ------------------------------------------------------------------------------------------------------------------
// the display structure
// ------------------------------------------------------------------------------------------------------------------

enum Input {
    File(BufReader<File>),
    Stdin,
}
enum Output {
    File(BufWriter<File>),
    Stdout,
}

/// The part of `struct display` that the libpng callbacks touch.
struct Shared {
    errset: bool,
    errlevel: i32,
    operation: String,
    filename: Option<String>,
    output_file: String,
    fp_in: Option<Input>,
    fp_out: Option<Output>,
    read_size: usize,
    write_size: usize,
    no_warnings: bool,
    results: u32,
    options: u32,
}

/// `display_log`: returns `Err(Jump)` where C longjmps; exits with 99 where C exits.
// C: pngcp.c:display_log
fn display_log(sh: &RefCell<Shared>, level: i32, msg: &[u8]) -> R {
    let (jump, exit99) = {
        let mut s = sh.borrow_mut();
        s.results |= 1u32 << level;
        if level > (s.options & LEVEL_MASK) as i32 {
            let lp = match level {
                INFORMATION => "information",
                LIBPNG_WARNING => "warning(libpng)",
                APP_WARNING => "warning(pngcp)",
                APP_FAIL => "error(continuable)",
                LIBPNG_ERROR => "error(libpng)",
                LIBPNG_BUG => "bug(libpng)",
                APP_ERROR => "error(pngcp)",
                USER_ERROR => "error(user)",
                _ => "bug(pngcp)",
            };
            let mut line: Vec<u8> = Vec::new();
            line.extend_from_slice(s.filename.as_deref().unwrap_or("<stdin>").as_bytes());
            line.extend_from_slice(b": ");
            line.extend_from_slice(lp.as_bytes());
            line.extend_from_slice(b": ");
            line.extend_from_slice(s.operation.as_bytes());
            line.extend_from_slice(b": ");
            line.extend_from_slice(msg);
            line.push(b'\n');
            stderr_write(&line);
        }
        if level > APP_FAIL || (level > ERRORS && (s.options & CONTINUE) == 0) {
            if s.errset {
                s.errlevel = level;
                (true, false)
            } else {
                (false, true)
            }
        } else {
            (false, false)
        }
    };
    if jump {
        return Err(Jump);
    }
    if exit99 {
        exit(99);
    }
    Ok(())
}

#[derive(Clone, Copy, Default)]
struct Stack {
    best_size: usize,
    lo_size: usize,
    hi_size: usize,
    lo: i32,
    hi: i32,
    best_val: i32,
    opt_string_end: usize,
    opt: u8,
    entry: u8,
    end: bool,
}

struct Display {
    sh: Rc<RefCell<Shared>>,
    options_tab: Vec<OptionDef>,

    read_pp: Option<Box<Png>>,
    ip: Option<Box<Info>>,
    text_ptr: Option<Vec<Text>>,
    text_stashed: bool,

    best_size: usize,
    size: usize,
    w: u32,
    h: u32,
    bpp: i32,
    ct: u8,
    min_window_bits: i32,

    entry: Vec<u8>,
    value: Vec<i32>,

    csp: usize,
    nsp: usize,
    tsp: usize,
    opt_string_start: usize,
    stack: [Stack; SL],
    curr: String,
    best: String,
    namebuf: String,
    write_pp: Option<Box<Png>>,
}

/// `OPTIND`: constant indices of options (positions in [`build_options`]).
const IO_WINDOWBITS: u8 = 14;

// C: pngcp.c:display_init
fn display_init() -> Display {
    let tab = build_options();
    let n = tab.len();
    let sh = Shared {
        errset: false,
        errlevel: 0,
        operation: "internal error".into(),
        filename: Some("command line".into()),
        output_file: "no output file".into(),
        fp_in: None,
        fp_out: None,
        read_size: 0,
        write_size: 0,
        no_warnings: false,
        results: 0,
        options: WARNINGS as u32,
    };
    Display {
        sh: Rc::new(RefCell::new(sh)),
        options_tab: tab,
        read_pp: None,
        ip: None,
        text_ptr: None,
        text_stashed: false,
        best_size: 0,
        size: 0,
        w: 0,
        h: 0,
        bpp: 0,
        ct: 0,
        min_window_bits: -1,
        entry: vec![0; n],
        value: vec![0; n],
        csp: 0,
        nsp: 0,
        tsp: 0,
        opt_string_start: 0,
        stack: [Stack::default(); SL],
        curr: String::new(),
        best: String::new(),
        namebuf: String::new(),
        write_pp: None,
    }
}

const FILENAME_MAX: usize = 4096;

/// `fclose(dp->fp)` for the read side.
fn close_in(s: &mut Shared) {
    s.fp_in = None;
}
/// `fclose(dp->fp)` for the write side: returns true on failure.
fn close_out(s: &mut Shared) -> std::result::Result<(), std::io::Error> {
    match s.fp_out.take() {
        Some(Output::File(mut f)) => f.flush(),
        Some(Output::Stdout) => {
            stdout_close();
            Ok(())
        }
        None => Ok(()),
    }
}

impl Display {
    fn log(&self, level: i32, msg: String) -> R {
        display_log(&self.sh, level, msg.as_bytes())
    }

    fn options_flags(&self) -> u32 {
        self.sh.borrow().options
    }

    // C: pngcp.c:display_clean_read
    fn display_clean_read(&mut self, freeinfo: bool) {
        if let Some(pp) = self.read_pp.take() {
            let info = if freeinfo { self.ip.take() } else { None };
            Png::destroy_read_struct(pp, info, None);
        }
        close_in(&mut self.sh.borrow_mut());
    }

    // C: pngcp.c:display_clean_write
    fn display_clean_write(&mut self, freeinfo: bool) {
        {
            let mut s = self.sh.borrow_mut();
            let _ = close_out(&mut s);
        }
        if let Some(pp) = self.write_pp.take() {
            if freeinfo {
                if let Some(mut info) = self.ip.take() {
                    pp.destroy_write_struct(Some(&mut info));
                } else {
                    pp.destroy_write_struct(None);
                }
            } else {
                pp.destroy_write_struct(None);
            }
        }
    }

    // C: pngcp.c:display_clean
    fn display_clean(&mut self) {
        self.display_clean_read(true);
        self.display_clean_write(true);
        self.sh.borrow_mut().output_file.clear(); // dp->output_file = NULL (never printed again)
        if self.text_stashed {
            self.text_stashed = false;
            self.text_ptr = None;
        }
        // leave the filename for error detection
        self.sh.borrow_mut().results = 0;
    }

    // C: pngcp.c:text_stash
    fn text_stash(&mut self) {
        if !self.text_stashed {
            let n = match (&self.write_pp, &self.ip) {
                (Some(pp), Some(ip)) => pp.get_text(ip).to_vec(),
                _ => Vec::new(),
            };
            if !n.is_empty() {
                self.text_ptr = Some(n);
            }
            self.text_stashed = true;
        }
    }

    // C: pngcp.c:text_restore
    fn text_restore(&mut self) -> R {
        if self.text_stashed {
            if let (Some(t), Some(pp), Some(ip)) =
                (&self.text_ptr, &mut self.write_pp, &mut self.ip)
            {
                let r = pp.set_text(ip, t);
                if r.is_err() {
                    return Err(Jump);
                }
            }
        }
        Ok(())
    }

    // C: pngcp.c:option_index
    fn option_index(&self, opt: &[u8]) -> R<u8> {
        for (j, o) in self.options_tab.iter().enumerate() {
            if o.name.as_bytes() == opt {
                return Ok(j as u8);
            }
        }
        let errset = self.sh.borrow().errset;
        let mut m = Vec::new();
        m.extend_from_slice(opt);
        m.extend_from_slice(b": unknown option");
        display_log(
            &self.sh,
            if errset { INTERNAL_ERROR } else { USER_ERROR },
            &m,
        )?;
        std::process::abort()
    }

    fn optind(&self, name: &str) -> R<u8> {
        self.option_index(name.as_bytes())
    }

    // C: pngcp.c:get_option
    fn get_option(&self, opt: &str) -> R<Option<i32>> {
        let i = self.option_index(opt.as_bytes())? as usize;
        if self.entry[i] != 0 {
            Ok(Some(self.value[i]))
        } else {
            Ok(None)
        }
    }

    // C: pngcp.c:set_opt_string_
    fn set_opt_string_(&mut self, sp: usize, opt: u8, entry_name: Nm) -> usize {
        let offset = if sp > 0 {
            self.stack[sp - 1].opt_string_end
        } else {
            self.opt_string_start
        };
        let add = if entry_name == Nm::Lo {
            format!(
                " --{}={}",
                self.options_tab[opt as usize].name, self.value[opt as usize]
            )
        } else {
            format!(
                " --{}={}",
                self.options_tab[opt as usize].name,
                entry_name.text()
            )
        };
        self.curr.truncate(offset);
        self.curr.push_str(&add);
        assert!(self.curr.len() < 32 * SL);
        self.curr.len()
    }

    // C: pngcp.c:set_opt_string
    fn set_opt_string(&mut self, sp: usize) {
        let opt = self.stack[sp].opt;
        let name = self.options_tab[opt as usize].values[self.stack[sp].entry as usize].name;
        self.stack[sp].opt_string_end = self.set_opt_string_(sp, opt, name);
    }

    // C: pngcp.c:record_opt
    fn record_opt(&mut self, opt: u8, entry_name: Nm) {
        let sp = self.csp;
        if sp >= self.tsp {
            let offset = self.set_opt_string_(sp, opt, entry_name);
            if sp > 0 {
                self.stack[sp - 1].opt_string_end = offset;
            } else {
                self.opt_string_start = offset;
            }
        }
    }

    // C: pngcp.c:opt_list_end
    fn opt_list_end(&self, opt: u8, entry: u8) -> bool {
        let o = &self.options_tab[opt as usize];
        let e = entry as usize;
        if o.values[e].name == Nm::Lo {
            e + 1 >= o.values.len()
                || o.values[e + 1].name != Nm::Hi
                || o.values[e + 1].value <= self.value[opt as usize]
        } else {
            e + 1 >= o.values.len() || o.values[e + 1].name == Nm::All
        }
    }

    // C: pngcp.c:push_opt
    fn push_opt(&mut self, sp: usize, opt: u8, search: bool) -> R {
        assert!(sp == self.tsp && sp < SL);
        let o = opt as usize;
        let mut entry = self.options_tab[o].values.len();
        assert!(entry > 0);
        let mut entry_name;
        loop {
            entry -= 1;
            entry_name = self.options_tab[o].values[entry].name;
            if entry_name == Nm::Lo || entry == 0 {
                break;
            }
        }
        self.tsp = sp + 1;
        self.stack[sp].best_size = MAX_SIZE;
        self.stack[sp].lo_size = MAX_SIZE;
        self.stack[sp].hi_size = MAX_SIZE;
        if search && entry_name == Nm::Lo {
            self.stack[sp].lo = self.options_tab[o].values[entry].value;
            assert!(
                entry + 1 < self.options_tab[o].values.len()
                    && self.options_tab[o].values[entry + 1].name == Nm::Hi
            );
            self.stack[sp].hi = self.options_tab[o].values[entry + 1].value;
        } else {
            self.stack[sp].lo = i32::MAX;
            self.stack[sp].hi = i32::MIN;
        }
        self.stack[sp].opt = opt;
        self.stack[sp].entry = entry as u8;
        let v = self.options_tab[o].values[entry].value;
        self.value[o] = v;
        self.stack[sp].best_val = v;
        self.set_opt_string(sp);
        if self.opt_list_end(opt, entry as u8) {
            self.stack[sp].end = true;
            if opt as i32 != self.min_window_bits {
                self.log(
                    APP_WARNING,
                    format!("{}: only testing one value", self.options_tab[o].name),
                )?;
            }
        } else {
            self.stack[sp].end = false;
            self.nsp = self.tsp;
        }
        self.text_stash();
        Ok(())
    }

    // C: pngcp.c:next_opt
    fn next_opt(&mut self, sp: usize) {
        let mut search = false;
        assert!(sp + 1 == self.tsp && !self.stack[sp].end);
        let opt = self.stack[sp].opt;
        let o = opt as usize;
        let mut entry = self.stack[sp].entry;
        assert!((entry as usize) + 1 < self.options_tab[o].values.len());
        let entry_name = self.options_tab[o].values[entry as usize].name;

        if entry_name == Nm::Lo {
            if self.stack[sp].lo > self.stack[sp].hi {
                self.value[o] += 1;
            } else {
                let mut best_size = self.stack[sp].best_size;
                let mut lo = self.stack[sp].lo;
                let mut hi = self.stack[sp].hi;
                let mut val = self.value[o];
                search = true;
                assert!(best_size < MAX_SIZE);
                if val == lo {
                    self.stack[sp].lo_size = best_size;
                    assert!(hi > val);
                    if hi == val + 1 {
                        self.stack[sp].end = true;
                    }
                    val = hi;
                } else if val == hi {
                    self.stack[sp].hi_size = best_size;
                    assert!(val > lo + 1);
                    if val == lo + 2 {
                        self.stack[sp].end = true;
                    }
                    val = (lo + val) / 2;
                } else {
                    let mut lo_size = self.stack[sp].lo_size;
                    let mut hi_size = self.stack[sp].hi_size;
                    assert!(lo_size < MAX_SIZE && hi_size < MAX_SIZE);
                    if val < lo {
                        self.stack[sp].lo = val;
                        self.stack[sp].lo_size = best_size;
                        val = lo;
                        best_size = lo_size;
                        lo = self.stack[sp].lo;
                        lo_size = self.stack[sp].lo_size;
                    } else if val > hi {
                        self.stack[sp].hi = val;
                        self.stack[sp].hi_size = best_size;
                        val = hi;
                        best_size = hi_size;
                        hi = self.stack[sp].hi;
                        hi_size = self.stack[sp].hi_size;
                    }
                    assert!(lo < val && val < hi);
                    if hi == lo + 3 {
                        val = lo + if val == lo + 1 { 2 } else { 1 };
                        assert!(lo < val && val < hi);
                        self.stack[sp].end = true;
                    } else {
                        assert!(hi > lo + 3);
                        if lo_size <= best_size && best_size <= hi_size {
                            if val == lo + 1 {
                                val += 1;
                                self.stack[sp].end = true;
                            } else {
                                hi = val;
                                self.stack[sp].hi = hi;
                                self.stack[sp].hi_size = best_size;
                                val = (lo + val) / 2;
                            }
                        } else if lo_size >= best_size && best_size >= hi_size {
                            if val == hi - 1 {
                                val -= 1;
                                self.stack[sp].end = true;
                            } else {
                                lo = val;
                                self.stack[sp].lo = lo;
                                self.stack[sp].lo_size = best_size;
                                val = (val + hi) / 2;
                            }
                        } else if lo_size <= hi_size {
                            self.stack[sp].hi = val;
                            self.stack[sp].hi_size = best_size;
                            hi -= 1;
                            val = hi;
                        } else {
                            self.stack[sp].lo = val;
                            self.stack[sp].lo_size = best_size;
                            lo += 1;
                            val = lo;
                        }
                        assert!(hi > lo + 1);
                        if hi <= lo + 2 {
                            self.stack[sp].end = true;
                        }
                    }
                }
                assert!(val != self.stack[sp].best_val);
                self.value[o] = val;
                self.stack[sp].best_size = MAX_SIZE;
            }
        } else {
            entry += 1;
            self.value[o] = self.options_tab[o].values[entry as usize].value;
            self.stack[sp].entry = entry;
        }

        self.set_opt_string(sp);

        if !search && self.opt_list_end(opt, entry) {
            self.stack[sp].end = true;
        } else if !self.stack[sp].end {
            self.nsp = self.tsp;
        }
    }

    // C: pngcp.c:compare_option
    fn compare_option(&self, sp: usize) -> i32 {
        let opt = self.stack[sp].opt as usize;
        if self.stack[sp].best_val < self.value[opt] {
            -1
        } else if self.stack[sp].best_val > self.value[opt] {
            if self.stack[sp].lo <= self.stack[sp].hi {
                1
            } else {
                -1
            }
        } else {
            0
        }
    }

    // C: pngcp.c:advance_opt
    fn advance_opt(&mut self, opt: u8, search: bool) -> R<bool> {
        let sp = self.csp;
        self.csp += 1;
        assert!(sp >= self.nsp);
        if sp >= self.tsp {
            self.push_opt(sp, opt, search)?;
            Ok(true)
        } else {
            let mut ret = false;
            let write_size = self.sh.borrow().write_size;
            assert!(write_size > 0 && write_size < MAX_SIZE);
            if self.stack[sp].best_size > write_size
                || (self.stack[sp].best_size == write_size && self.compare_option(sp) > 0)
            {
                self.stack[sp].best_size = write_size;
                self.stack[sp].best_val = self.value[opt as usize];
            }
            if sp + 1 >= self.tsp {
                self.next_opt(sp);
                ret = true;
            } else if !self.stack[sp].end {
                self.nsp = sp + 1;
            }
            Ok(ret)
        }
    }

    // C: pngcp.c:getallopts_
    fn getallopts_(&mut self, opt: u8, record: bool) -> R<Option<i32>> {
        let o = opt as usize;
        if self.entry[o] != 0 {
            let entry_name = self.options_tab[o].values[self.entry[o] as usize - 1].name;
            if entry_name == Nm::All {
                self.advance_opt(opt, false)?;
            } else if record {
                self.record_opt(opt, entry_name);
            }
            Ok(Some(self.value[o]))
        } else {
            Ok(None)
        }
    }

    // C: pngcp.c:getallopts
    fn getallopts(&mut self, opt_str: &str) -> R<Option<i32>> {
        let o = self.option_index(opt_str.as_bytes())?;
        self.getallopts_(o, false)
    }

    // C: pngcp.c:getsearchopts
    fn getsearchopts(&mut self, opt_str: &str) -> R<Option<i32>> {
        let opt = self.option_index(opt_str.as_bytes())?;
        let o = opt as usize;
        let mut record = self.options_tab[o].search != 0;

        if let Some(v) = self.getallopts_(opt, record)? {
            return Ok(Some(v));
        } else if !record {
            return Ok(None);
        }

        let istrat = self.optind("strategy")?;
        let entry_name = Nm::Lo;

        if opt == istrat {
            self.advance_opt(opt, false)?;
            record = false;
        } else if opt == self.optind("level")? {
            let st = self.value[istrat as usize];
            if st == Z_RLE || st == Z_HUFFMAN_ONLY {
                self.value[o] = 1;
            } else {
                self.advance_opt(opt, true)?;
                record = false;
            }
        } else if opt == self.optind("windowBits")? {
            let st = self.value[istrat as usize];
            if st == Z_HUFFMAN_ONLY {
                self.value[o] = 8;
            } else if st == Z_RLE {
                self.value[o] = 9;
            } else {
                self.advance_opt(opt, true)?;
                record = false;
            }
        } else if opt == self.optind("memLevel")? {
            self.value[o] = MAX_MEM_LEVEL;
        } else {
            unreachable!("reached");
        }

        if record {
            self.record_opt(opt, entry_name);
        }
        Ok(Some(self.value[o]))
    }

    // C: pngcp.c:find_val
    fn find_val(&mut self, opt: u8, s: &[u8]) -> R<i32> {
        let o = opt as usize;
        let mut rlo = i32::MAX as i64;
        let mut rhi = i32::MIN as i64;
        let mut irange = 0u8;
        for j in 1..=self.options_tab[o].values.len() {
            let e = self.options_tab[o].values[j - 1];
            if e.name.text().as_bytes() == s {
                self.entry[o] = j as u8;
                return Ok(e.value);
            } else if e.name == Nm::Lo {
                rlo = e.value as i64;
                irange = j as u8;
            } else if e.name == Nm::Hi {
                rhi = e.value as i64;
            }
        }
        if irange > 0 {
            let (l, consumed) = strtol0(s);
            // `ep == str+len`: the whole (length-limited) string was consumed
            if consumed == s.len() && l >= rlo && l <= rhi {
                self.entry[o] = irange;
                return Ok(l as i32);
            }
        }
        let errset = self.sh.borrow().errset;
        let mut m = Vec::new();
        m.extend_from_slice(self.options_tab[o].name.as_bytes());
        m.extend_from_slice(b": unknown value setting '");
        m.extend_from_slice(s);
        m.extend_from_slice(b"'");
        display_log(
            &self.sh,
            if errset { INTERNAL_ERROR } else { USER_ERROR },
            &m,
        )?;
        std::process::abort()
    }

    // C: pngcp.c:opt_check
    fn opt_check(&mut self, arg: Option<&[u8]>) -> R<bool> {
        assert!(!self.sh.borrow().errset);
        let arg = match arg {
            Some(a) if a.len() >= 2 && a[0] == b'-' && a[1] == b'-' => a,
            _ => return Ok(false),
        };
        let negate = arg[2..].starts_with(b"no-");
        let arg = if negate { &arg[5..] } else { &arg[2..] };
        let mut i = 0;
        while i < arg.len() && arg[i] != b'=' {
            i += 1;
        }
        let j = self.option_index(&arg[..i])?;
        let ju = j as usize;
        let val: i32;
        if i == arg.len() {
            val = self.options_tab[ju].values[negate as usize].value;
            self.entry[ju] = negate as u8 + 1;
        } else {
            let list = &arg[i + 1..];
            if self.options_tab[ju].opt != LIST {
                let mut v = self.find_val(j, list)?;
                if negate {
                    if self.options_tab[ju].opt < OPTION {
                        v = (v == 0) as i32;
                    } else {
                        let mut m = Vec::new();
                        m.extend_from_slice(&arg[..i]);
                        m.extend_from_slice(b": option=arg cannot be negated");
                        display_log(&self.sh, USER_ERROR, &m)?;
                        std::process::abort();
                    }
                }
                val = v;
            } else {
                let mut v = if negate {
                    self.options_tab[ju].values[0].value
                } else {
                    0
                };
                let mut list = list;
                while !list.is_empty() {
                    let mut iv = 0;
                    loop {
                        iv += 1;
                        if iv >= list.len() || list[iv] == b',' {
                            break;
                        }
                    }
                    let vv = self.find_val(j, &list[..iv])?;
                    if negate {
                        v &= !vv;
                    } else {
                        v |= vv;
                    }
                    list = &list[iv..];
                    if !list.is_empty() {
                        list = &list[1..];
                    }
                }
                val = v;
            }
        }
        self.value[ju] = val;
        let oo = self.options_tab[ju].opt;
        if oo < LEVEL_MASK {
            if val != 0 {
                let mut s = self.sh.borrow_mut();
                s.options = (s.options & !LEVEL_MASK) | oo;
            } else {
                let mut m = Vec::new();
                m.extend_from_slice(&arg[..i]);
                m.extend_from_slice(
                    b": messages cannot be turned off individually; set a message level",
                );
                display_log(&self.sh, USER_ERROR, &m)?;
            }
        } else if oo < OPTION {
            let mut s = self.sh.borrow_mut();
            if val != 0 {
                s.options |= oo;
            } else {
                s.options &= !oo;
            }
        }
        Ok(true)
    }

    // C: pngcp.c:isdir
    fn isdir(&self, pathname: Option<&str>) -> R<bool> {
        match pathname {
            None => Ok(false),
            Some("") => Ok(true),
            Some(p) => match std::fs::metadata(path_of(p.as_bytes())) {
                Ok(m) => {
                    if m.is_dir() {
                        return Ok(true);
                    }
                    if let Err(e) = access_w(p) {
                        self.log(
                            USER_ERROR,
                            format!("{}: cannot be written ({})", p, strerror(&e)),
                        )?;
                    }
                    Ok(false)
                }
                Err(e) => {
                    if !is_enoent(&e) {
                        self.log(
                            USER_ERROR,
                            format!("{}: invalid output name ({})", p, strerror(&e)),
                        )?;
                    }
                    Ok(false)
                }
            },
        }
    }

    // C: pngcp.c:makename
    fn makename(&mut self, dir: Option<&str>, infile: Option<&str>) -> R {
        self.namebuf.clear();
        let (dir, infile) = match (dir, infile) {
            (Some(d), Some(i)) => (d, i),
            _ => return self.log(INTERNAL_ERROR, "NULL name to makename".into()),
        };
        let dsize = dir.len();
        if dsize <= FILENAME_MAX - 2 {
            let inb = infile.as_bytes();
            let isize_ = inb.len();
            // C: infile[isize-1] with isize == 0 would read before the string; treat as no trailing '/'.
            if isize_ > 0 && inb[isize_ - 1] == b'/' {
                self.log(INTERNAL_ERROR, "infile with trailing /".into())?;
            }
            let mut nb = String::from(dir);
            if dsize > 0 && !nb.ends_with('/') {
                nb.push('/');
            }
            let dsize = nb.len();
            let mut istart = isize_.saturating_sub(1);
            while istart > 0 && inb[istart - 1] != b'/' {
                istart -= 1;
            }
            let rest = &infile[istart..];
            if dsize + rest.len() < FILENAME_MAX {
                nb.push_str(rest);
                self.namebuf = nb;
                let nbc = self.namebuf.clone();
                if self.isdir(Some(&nbc))? {
                    self.log(USER_ERROR, format!("{}: output file is a directory", nbc))?;
                }
            } else {
                self.log(
                    USER_ERROR,
                    format!("{}{}: output file name too long", nb, rest),
                )?;
            }
        } else {
            self.log(
                USER_ERROR,
                format!("{}: output directory name too long", dir),
            )?;
        }
        Ok(())
    }

    // C: pngcp.c:display_start_read
    fn display_start_read(&mut self, filename: Option<&str>) -> R {
        {
            let mut s = self.sh.borrow_mut();
            match filename {
                Some(f) => {
                    s.filename = Some(f.to_string());
                    match File::open(path_of(f.as_bytes())) {
                        Ok(fp) => s.fp_in = Some(Input::File(BufReader::new(fp))),
                        Err(e) => {
                            s.fp_in = None;
                            drop(s);
                            self.w = 0;
                            self.h = 0;
                            self.bpp = 0;
                            self.size = 0;
                            self.sh.borrow_mut().read_size = 0;
                            return self
                                .log(USER_ERROR, format!("file open failed ({})", strerror(&e)));
                        }
                    }
                }
                None => {
                    s.filename = Some("<stdin>".into());
                    s.fp_in = Some(Input::Stdin);
                }
            }
            s.read_size = 0;
        }
        self.w = 0;
        self.h = 0;
        self.bpp = 0;
        self.size = 0;
        Ok(())
    }

    // C: pngcp.c:read_png
    fn read_png(&mut self, filename: Option<&str>) -> R {
        if self.read_pp.is_some() {
            self.log(APP_FAIL, "unexpected png_read_struct".into())?;
            self.display_clean_read(true);
        }

        self.display_start_read(filename)?;

        let sh_e = self.sh.clone();
        let sh_w = self.sh.clone();
        let error_fn: ErrorFn =
            Box::new(
                move |_pp, msg| match display_log(&sh_e, LIBPNG_ERROR, msg) {
                    Ok(()) => None,
                    Err(_) => Some(sh_e.borrow().errlevel),
                },
            );
        let warn_fn: WarnFn = Box::new(move |_pp, msg| {
            let nw = sh_w.borrow().no_warnings;
            if !nw {
                let _ = display_log(&sh_w, LIBPNG_WARNING, msg);
            }
            None
        });
        self.read_pp =
            Png::create_read_struct(PNG_LIBPNG_VER_STRING, 0, Some(error_fn), Some(warn_fn));
        if self.read_pp.is_none() {
            self.log(LIBPNG_ERROR, "failed to create read struct".into())?;
        }
        let flags = self.options_flags();
        {
            let pp = self.read_pp.as_mut().unwrap();
            pp.set_benign_errors(1);
            if flags & FIX_INDEX != 0 {
                pp.set_check_for_invalid_index(1);
            } else if flags & IGNORE_INDEX != 0 {
                pp.set_check_for_invalid_index(-1);
            }
        }

        if self.ip.is_some() {
            self.log(APP_FAIL, "read_png: freeing old info struct".into())?;
            let pp = self.read_pp.as_mut().unwrap();
            pp.destroy_info_struct(&mut self.ip);
        }

        {
            let pp = self.read_pp.as_mut().unwrap();
            self.ip = pp.create_info_struct();
            if self.ip.is_none() {
                let e = pp.error("failed to create info struct");
                let _ = e;
                return Err(Jump);
            }
        }

        // Set the IO handling
        let sh_r = self.sh.clone();
        let read_fn: ReadFn = Box::new(move |_pp, data| {
            let size = data.len();
            let res: std::result::Result<(), std::io::Error> = {
                let mut s = sh_r.borrow_mut();
                if size == 0 {
                    Ok(())
                } else {
                    match s.fp_in.as_mut() {
                        Some(Input::File(f)) => f.read_exact(data),
                        Some(Input::Stdin) => std::io::stdin().lock().read_exact(data),
                        None => Err(std::io::Error::from_raw_os_error(9)),
                    }
                }
            };
            match res {
                Ok(()) => {
                    sh_r.borrow_mut().read_size += size;
                    Ok(())
                }
                Err(e) => {
                    let msg = if e.kind() == std::io::ErrorKind::UnexpectedEof {
                        "PNG file truncated".to_string()
                    } else {
                        format!("PNG file read failed ({})", strerror(&e))
                    };
                    match display_log(&sh_r, LIBPNG_ERROR, msg.as_bytes()) {
                        Ok(()) => Ok(()),
                        Err(_) => {
                            let v = sh_r.borrow().errlevel;
                            Err(PngError {
                                message: msg.into_bytes(),
                                longjmp_val: v,
                            })
                        }
                    }
                }
            }
        });
        {
            let pp = self.read_pp.as_mut().unwrap();
            pp.set_read_fn(0, Some(read_fn));
            // PNG_HANDLE_AS_UNKNOWN_SUPPORTED
            let r = pp.set_keep_unknown_chunks(PNG_HANDLE_CHUNK_ALWAYS, None, 0);
            if r.is_err() {
                return Err(Jump);
            }
            // PNG_SET_USER_LIMITS_SUPPORTED
            pp.set_user_limits(0x7fffffff, 0x7fffffff);
        }

        // Now read the PNG.
        {
            let pp = self.read_pp.as_mut().unwrap();
            let ip = self.ip.as_mut().unwrap();
            let r = pp.read_png(ip, 0);
            if r.is_err() {
                return Err(Jump);
            }
        }
        {
            let pp = self.read_pp.as_ref().unwrap();
            let ip = self.ip.as_ref().unwrap();
            self.w = pp.get_image_width(ip);
            self.h = pp.get_image_height(ip);
            self.ct = pp.get_color_type(ip);
            self.bpp = pp.get_bit_depth(ip) as i32 * pp.get_channels(ip) as i32;
        }
        {
            let rb = self
                .ip
                .as_ref()
                .map(|ip| self.read_pp.as_ref().unwrap().get_rowbytes(ip))
                .unwrap_or(0);
            if rb == 0 {
                let pp = self.read_pp.as_mut().unwrap();
                let _ = pp.error("invalid row byte count from libpng");
                return Err(Jump);
            }
            if (MAX_SIZE - self.h as usize) / rb < self.h as usize {
                let pp = self.read_pp.as_mut().unwrap();
                let _ = pp.error("image too large");
                return Err(Jump);
            }
            self.size = rb * self.h as usize + self.h as usize;
        }

        if self.ct == PNG_COLOR_TYPE_PALETTE && (self.options_flags() & FIX_INDEX) != 0 {
            let pp = self.read_pp.as_mut().unwrap();
            let ip = self.ip.as_mut().unwrap();
            let max = pp.get_palette_max(ip);
            let (num, palette): (i32, Vec<Color>) = match pp.get_PLTE(ip) {
                Some((p, n)) => (n, p.to_vec()),
                None => (-1, Vec::new()),
            };
            if pp.get_PLTE(ip).is_none() || max < 0 || num <= 0 || palette.is_empty() {
                self.log(LIBPNG_ERROR, "invalid png_get_PLTE result".into())?;
            }
            let pp = self.read_pp.as_mut().unwrap();
            let ip = self.ip.as_mut().unwrap();
            if max >= num {
                let mut newpal = [Color::default(); 256];
                let mut i = 0usize;
                while (i as i32) < num {
                    newpal[i] = palette[i];
                    i += 1;
                }
                while (i as i32) <= max {
                    newpal[i] = Color {
                        red: 0xbe,
                        green: 0xad,
                        blue: 0xed,
                    };
                    i += 1;
                }
                let r = pp.set_PLTE(ip, &newpal[..i], i as i32);
                if r.is_err() {
                    return Err(Jump);
                }
            }
        }

        self.display_clean_read(false);
        self.sh.borrow_mut().operation = "none".into();
        Ok(())
    }

    // C: pngcp.c:display_start_write
    fn display_start_write(&mut self, filename: Option<&str>) -> R {
        assert!(self.sh.borrow().fp_in.is_none() && self.sh.borrow().fp_out.is_none());
        let flags = self.options_flags();
        if flags & NOWRITE != 0 {
            self.sh.borrow_mut().output_file = "<no write>".into();
        } else {
            match filename {
                Some(f) => {
                    let r = File::create(path_of(f.as_bytes()));
                    let mut s = self.sh.borrow_mut();
                    s.output_file = f.to_string();
                    match r {
                        Ok(fp) => s.fp_out = Some(Output::File(BufWriter::new(fp))),
                        Err(e) => {
                            drop(s);
                            return self.log(
                                USER_ERROR,
                                format!("{}: file open failed ({})", f, strerror(&e)),
                            );
                        }
                    }
                }
                None => {
                    let mut s = self.sh.borrow_mut();
                    s.output_file = "<stdout>".into();
                    s.fp_out = Some(Output::Stdout);
                }
            }
        }
        Ok(())
    }

    fn search_compression(&mut self) -> R {
        // SET(strategy, strategy); SET(windowBits, window_bits); SET(level, level); SET(memLevel, mem_level);
        for (name, which) in [
            ("strategy", 0),
            ("windowBits", 1),
            ("level", 2),
            ("memLevel", 3),
        ] {
            if let Some(val) = self.getsearchopts(name)? {
                self.apply_compression(which, val);
            }
        }
        Ok(())
    }

    fn set_compression(&mut self) -> R {
        for (name, which) in [
            ("strategy", 0),
            ("windowBits", 1),
            ("level", 2),
            ("memLevel", 3),
        ] {
            if let Some(val) = self.getallopts(name)? {
                self.apply_compression(which, val);
            }
        }
        Ok(())
    }

    fn apply_compression(&mut self, which: i32, val: i32) {
        let pp = self.write_pp.as_mut().unwrap();
        match which {
            0 => pp.set_compression_strategy(val),
            1 => pp.set_compression_window_bits(val),
            2 => pp.set_compression_level(val),
            _ => pp.set_compression_mem_level(val),
        }
    }

    fn set_text_compression(&mut self) -> R {
        for (name, which) in [
            ("text-strategy", 0),
            ("text-windowBits", 1),
            ("text-level", 2),
            ("text-memLevel", 3),
        ] {
            if let Some(val) = self.getallopts(name)? {
                let pp = self.write_pp.as_mut().unwrap();
                match which {
                    0 => pp.set_text_compression_strategy(val),
                    1 => pp.set_text_compression_window_bits(val),
                    2 => pp.set_text_compression_level(val),
                    _ => pp.set_text_compression_mem_level(val),
                }
            }
        }
        Ok(())
    }

    // C: pngcp.c:write_png
    fn write_png(&mut self, destname: Option<&str>) -> R {
        if self.ip.is_none() {
            self.log(INTERNAL_ERROR, "missing png_info".into())?;
        }
        if self.write_pp.is_some() {
            self.log(APP_FAIL, "unexpected png_write_struct".into())?;
            self.display_clean_write(false);
        }

        self.display_start_write(destname)?;

        let sh_e = self.sh.clone();
        let sh_w = self.sh.clone();
        let error_fn: ErrorFn =
            Box::new(
                move |_pp, msg| match display_log(&sh_e, LIBPNG_ERROR, msg) {
                    Ok(()) => None,
                    Err(_) => Some(sh_e.borrow().errlevel),
                },
            );
        let warn_fn: WarnFn = Box::new(move |_pp, msg| {
            let nw = sh_w.borrow().no_warnings;
            if !nw {
                let _ = display_log(&sh_w, LIBPNG_WARNING, msg);
            }
            None
        });
        self.write_pp =
            Png::create_write_struct(PNG_LIBPNG_VER_STRING, 0, Some(error_fn), Some(warn_fn));
        if self.write_pp.is_none() {
            self.log(LIBPNG_ERROR, "failed to create write png_struct".into())?;
        }
        self.write_pp.as_mut().unwrap().set_benign_errors(1);

        let sh_o = self.sh.clone();
        let write_fn: WriteFn = Box::new(move |pp, data| {
            let size = data.len();
            let res: Option<std::io::Error> = {
                let mut s = sh_o.borrow_mut();
                match s.fp_out.as_mut() {
                    None => None,
                    Some(Output::File(f)) => {
                        if size == 0 {
                            Some(std::io::Error::from_raw_os_error(0))
                        } else {
                            f.write_all(data).err()
                        }
                    }
                    Some(Output::Stdout) => {
                        if size == 0 || !stdout_write(data) {
                            Some(std::io::Error::from_raw_os_error(if size == 0 {
                                0
                            } else {
                                9
                            }))
                        } else {
                            None
                        }
                    }
                }
            };
            match res {
                None => {
                    let mut s = sh_o.borrow_mut();
                    s.write_size = s.write_size.wrapping_add(size);
                    if s.write_size < size || s.write_size == MAX_SIZE {
                        drop(s);
                        return Err(pp.error("IDAT size overflow"));
                    }
                    Ok(())
                }
                Some(e) => {
                    let of = sh_o.borrow().output_file.clone();
                    let msg = format!("{}: PNG file write failed ({})", of, strerror(&e));
                    match display_log(&sh_o, USER_ERROR, msg.as_bytes()) {
                        Ok(()) => Ok(()),
                        Err(_) => {
                            let v = sh_o.borrow().errlevel;
                            Err(PngError {
                                message: msg.into_bytes(),
                                longjmp_val: v,
                            })
                        }
                    }
                }
            }
        });
        self.write_pp
            .as_mut()
            .unwrap()
            .set_write_fn(0, Some(write_fn), None);

        if self.options_flags() & IGNORE_INDEX != 0 {
            self.write_pp
                .as_mut()
                .unwrap()
                .set_check_for_invalid_index(-1);
        }

        self.text_restore()?;

        {
            let pp = self.write_pp.as_mut().unwrap();
            if pp
                .set_keep_unknown_chunks(PNG_HANDLE_CHUNK_ALWAYS, None, 0)
                .is_err()
            {
                return Err(Jump);
            }
            pp.set_user_limits(0x7fffffff, 0x7fffffff);
        }

        // OPTION HANDLING
        self.tsp = self.nsp;
        self.nsp = 0;
        self.csp = 0;
        if self.options_flags() & SEARCH != 0 {
            self.search_compression()?;
        } else {
            self.set_compression()?;
        }
        self.set_text_compression()?;

        if let Some(val) = self.get_option("IDAT-size")? {
            let pp = self.write_pp.as_mut().unwrap();
            if pp.set_compression_buffer_size(val as usize).is_err() {
                return Err(Jump);
            }
        }

        if let Some(val) = self.get_option("filter")? {
            let pp = self.write_pp.as_mut().unwrap();
            if pp.set_filter(PNG_FILTER_TYPE_BASE as i32, val).is_err() {
                return Err(Jump);
            }
        }

        self.sh.borrow_mut().write_size = 0;
        {
            let pp = self.write_pp.as_mut().unwrap();
            let ip = self.ip.as_mut().unwrap();
            if pp.write_png(ip, 0).is_err() {
                return Err(Jump);
            }
        }

        // Make sure the file was written ok:
        let had_fp = self.sh.borrow().fp_out.is_some();
        if had_fp {
            let r = {
                let mut s = self.sh.borrow_mut();
                close_out(&mut s)
            };
            if let Err(e) = r {
                self.log(
                    APP_ERROR,
                    format!(
                        "{}: write failed ({})",
                        destname.unwrap_or("stdout"),
                        strerror(&e)
                    ),
                )?;
            }
        }
        self.sh.borrow_mut().operation = "none".into();
        Ok(())
    }

    // C: pngcp.c:set_windowBits_hi
    fn set_window_bits_hi(&mut self) {
        let mut wb = MAX_WBITS;
        while wb > 8 && self.size <= 1usize << (wb - 1) {
            wb -= 1;
        }
        let o = &mut self.options_tab[IO_WINDOWBITS as usize];
        let mut i = o.values.len() as isize;
        loop {
            i -= 1;
            if i < 0 || o.values[i as usize].name == Nm::Hi {
                break;
            }
        }
        assert!(i > 1);
        o.values[i as usize].value = wb;
        i -= 1;
        assert!(o.values[i as usize].name == Nm::Lo);
        o.values[i as usize].value = if wb > 8 { 9 } else { 8 };
        if wb == 8 {
            self.min_window_bits = IO_WINDOWBITS as i32;
        }
    }

    // C: pngcp.c:better_options
    fn better_options(&self) -> bool {
        for sp in 0..self.csp {
            let c = self.compare_option(sp);
            if c < 0 {
                return false;
            } else if c > 0 {
                return true;
            }
        }
        unreachable!("unreached")
    }

    // C: pngcp.c:print_search_results
    fn print_search_results(&self) {
        let s = self.sh.borrow();
        let line = format!(
            "{} [{} x {} {} bpp {}, {} bytes] {} -> {} with '{}'\n",
            s.filename.as_deref().unwrap_or(""),
            self.w,
            self.h,
            self.bpp,
            cts(self.ct),
            self.size,
            s.read_size,
            self.best_size,
            self.best
        );
        stdout_str(&line);
        stdout_flush();
    }

    // C: pngcp.c:log_search
    fn log_search(&mut self, log_depth: usize) {
        if self.nsp <= log_depth {
            self.print_search_results();
            self.best_size = MAX_SIZE;
        }
    }

    // C: pngcp.c:cp_one_file
    fn cp_one_file(&mut self, filename: Option<&str>, destname: Option<&str>) -> R {
        {
            let mut s = self.sh.borrow_mut();
            s.filename = filename.map(|s| s.to_string());
            s.operation = "read".into();
            s.no_warnings = false;
        }

        if let Some(f) = filename {
            if let Err(e) = access_r(f) {
                self.log(
                    USER_ERROR,
                    format!("{}: invalid file name ({})", f, strerror(&e)),
                )?;
            }
        }

        self.read_png(filename)?;

        self.sh.borrow_mut().operation = "write".into();

        self.set_window_bits_hi();

        let log_depth = match self.get_option("log-depth")? {
            Some(v) if v >= 0 => v as usize,
            _ => 0,
        };

        let mut destname: Option<String> = destname.map(|s| s.to_string());
        if let Some(d) = destname.clone() {
            if self.isdir(Some(&d))? {
                self.makename(Some(&d), filename)?;
                destname = Some(self.namebuf.clone());
            } else if let Err(e) = access_w_exists(&d) {
                self.log(
                    USER_ERROR,
                    format!("{}: invalid output name ({})", d, strerror(&e)),
                )?;
            }
        }

        self.nsp = 0;
        self.curr.clear();
        self.opt_string_start = 0;
        self.best.clear();
        self.best_size = MAX_SIZE;
        self.write_png(destname.as_deref())?;

        self.best = self.curr.clone();
        self.best_size = self.sh.borrow().write_size;

        if self.nsp > 0 {
            assert!(self.curr.starts_with(' ') && self.tsp > 0);

            self.log_search(log_depth);
            self.sh.borrow_mut().no_warnings = true;

            let tmpname: Option<String> = destname.as_ref().map(|d| format!("{}.tmp", d));

            loop {
                self.display_clean_write(false);
                self.write_png(tmpname.as_deref())?;

                assert!(self.csp > 0);
                let ws = self.sh.borrow().write_size;
                if ws < self.best_size || (ws == self.best_size && self.better_options()) {
                    if let Some(d) = &destname {
                        if let Err(e) = std::fs::rename(
                            path_of(tmpname.as_ref().unwrap().as_bytes()),
                            path_of(d.as_bytes()),
                        ) {
                            self.log(
                                APP_ERROR,
                                format!(
                                    "rename {} {} failed ({})",
                                    tmpname.as_ref().unwrap(),
                                    d,
                                    strerror(&e)
                                ),
                            )?;
                        }
                    }
                    self.best = self.curr.clone();
                    self.best_size = ws;
                } else if let Some(t) = &tmpname {
                    if let Err(e) = std::fs::remove_file(path_of(t.as_bytes())) {
                        self.log(
                            APP_WARNING,
                            format!("unlink {} failed ({})", t, strerror(&e)),
                        )?;
                    }
                }

                self.log_search(log_depth);
                if self.nsp == 0 {
                    break;
                }
            }

            let bs = self.best_size;
            self.sh.borrow_mut().write_size = bs;
        }

        self.display_clean_write(true);
        Ok(())
    }

    // C: pngcp.c:cppng
    fn cppng(&mut self, file: Option<&str>, dest: Option<&str>) -> i32 {
        self.sh.borrow_mut().errset = true;
        let r = self.cp_one_file(file, dest);
        self.sh.borrow_mut().errset = false;
        match r {
            Ok(()) => 0,
            Err(Jump) => {
                let lvl = self.sh.borrow().errlevel;
                if lvl < ERRORS {
                    let _ = self.log(INTERNAL_ERROR, format!("unexpected return code {}", lvl));
                }
                lvl
            }
        }
    }
}

/// `access(path, R_OK)`
fn access_r(p: &str) -> std::result::Result<(), std::io::Error> {
    File::open(path_of(p.as_bytes())).map(|_| ())
}
/// `access(path, W_OK)`
fn access_w(p: &str) -> std::result::Result<(), std::io::Error> {
    std::fs::OpenOptions::new()
        .write(true)
        .open(path_of(p.as_bytes()))
        .map(|_| ())
}
/// `access(destname, W_OK) != 0 && errno != ENOENT` as an `Err` carrying the failure when it is not ENOENT.
fn access_w_exists(p: &str) -> std::result::Result<(), std::io::Error> {
    match access_w(p) {
        Ok(()) => Ok(()),
        Err(e) if is_enoent(&e) => Ok(()),
        Err(e) => Err(e),
    }
}

/// `checkdir`
fn checkdir(pathname: &str) -> bool {
    std::fs::metadata(path_of(pathname.as_bytes()))
        .map(|m| m.is_dir())
        .unwrap_or(false)
}

fn main() {
    let code = real_main();
    exit(code);
}

// C: pngcp.c:main
fn real_main() -> i32 {
    let argv: Vec<Vec<u8>> = args_bytes();
    let argc = argv.len();
    let argl: Vec<String> = argv
        .iter()
        .map(|a| String::from_utf8_lossy(a).into_owned())
        .collect();
    let mut d = display_init();

    d.sh.borrow_mut().operation = "options".into();
    let mut option_end = 1;
    while option_end < argc {
        match d.opt_check(Some(&argv[option_end])) {
            Ok(true) => option_end += 1,
            Ok(false) => break,
            Err(_) => exit(99),
        }
    }

    let flags = d.options_flags();
    if flags & NOWRITE == 0 && option_end + 2 < argc && !checkdir(&argl[argc - 1]) {
        stderr_write(
            format!(
                "pngcp: {}: directory required with more than two arguments\n",
                argl[argc - 1]
            )
            .as_bytes(),
        );
        return 99;
    }

    let mut errors = 0;
    let mut i = option_end;

    d.sh.borrow_mut().operation = "files".into();
    loop {
        let mut infile: Option<&str> = None;
        let mut outfile: Option<&str> = None;
        if i < argc {
            infile = Some(&argl[i]);
            i += 1;
            if d.options_flags() & NOWRITE == 0 && i < argc {
                outfile = Some(&argl[argc - 1]);
            }
        }

        let ret = d.cppng(infile, outfile);

        if ret != 0 {
            if ret > QUIET {
                return 99;
            }
        } else if !d.best.is_empty() {
            if d.best_size < MAX_SIZE {
                d.print_search_results();
            }
        } else if d.options_flags() & SIZES != 0 {
            let s = d.sh.borrow();
            let line = format!(
                "{} [{} x {} {} bpp {}, {} bytes] {} -> {} [0x{:x}]\n",
                infile.unwrap_or("(null)"),
                d.w,
                d.h,
                d.bpp,
                cts(d.ct),
                d.size,
                s.read_size,
                s.write_size,
                s.results
            );
            stdout_str(&line);
            stdout_flush();
        }

        {
            let (opts, results) = {
                let s = d.sh.borrow();
                (s.options, s.results)
            };
            let pass = if opts & STRICT != 0 {
                result_strict(results)
            } else {
                result_relaxed(results)
            };
            if !pass {
                errors += 1;
            }
            if opts & LOG != 0 {
                let mut line = format!("{}: pngcp", if pass { "PASS" } else { "FAIL" });
                for a in &argl[1..option_end] {
                    line.push(' ');
                    line.push_str(a);
                }
                if let Some(f) = infile {
                    line.push(' ');
                    line.push_str(f);
                }
                line.push('\n');
                stdout_str(&line);
                stdout_flush();
            }
        }

        d.display_clean();

        let nowrite = (d.options_flags() & NOWRITE == 0) as usize;
        if i + nowrite >= argc {
            break;
        }
    }

    d.display_clean();
    (errors != 0) as i32
}
