//! png_modifier: a png_store together with read-time chunk modification, the colour-encoding iterator and the error
//! limits used by the gamma tests.
// C: pngvalid.c (PNG FILE MODIFICATION ON READ .. MODIFICATIONS)

use super::*;
use std::cell::{Ref, RefCell, RefMut};
use std::rc::Rc;

/// `modifier_state`
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum ModifierState {
    Start,
    Signature,
    Ihdr,
}

/// `CIE_color`
#[derive(Clone, Copy, Default, Debug)]
pub struct CieColor {
    pub x: f64,
    pub y: f64,
    pub z: f64,
}

/// `color_encoding`
#[derive(Clone, Copy, Default, Debug)]
pub struct ColorEncoding {
    pub gamma: f64,
    pub red: CieColor,
    pub green: CieColor,
    pub blue: CieColor,
}

pub fn chromaticity_x(c: CieColor) -> f64 {
    c.x / (c.x + c.y + c.z)
}

pub fn chromaticity_y(c: CieColor) -> f64 {
    c.y / (c.x + c.y + c.z)
}

pub fn white_point(e: &ColorEncoding) -> CieColor {
    CieColor {
        x: e.red.x + e.green.x + e.blue.x,
        y: e.red.y + e.green.y + e.blue.y,
        z: e.red.z + e.green.z + e.blue.z,
    }
}

// C: pngvalid.c:normalize_color_encoding
pub fn normalize_color_encoding(e: &mut ColorEncoding) {
    let white_y = e.red.y + e.green.y + e.blue.y;
    if white_y != 1.0 {
        e.red.x /= white_y;
        e.red.y /= white_y;
        e.red.z /= white_y;
        e.green.x /= white_y;
        e.green.y /= white_y;
        e.green.z /= white_y;
        e.blue.x /= white_y;
        e.blue.y /= white_y;
        e.blue.z /= white_y;
    }
}

/// `safecat_color_encoding`
// C: pngvalid.c:safecat_color_encoding
pub fn fmt_color_encoding(e: Option<&ColorEncoding>, encoding_gamma: f64) -> String {
    let mut s = String::new();
    if let Some(e) = e {
        if encoding_gamma != 0.0 {
            s.push('(');
        }
        s.push_str("R(");
        s.push_str(&fmt_d(e.red.x, 4));
        s.push(',');
        s.push_str(&fmt_d(e.red.y, 4));
        s.push(',');
        s.push_str(&fmt_d(e.red.z, 4));
        s.push_str("),G(");
        s.push_str(&fmt_d(e.green.x, 4));
        s.push(',');
        s.push_str(&fmt_d(e.green.y, 4));
        s.push(',');
        s.push_str(&fmt_d(e.green.z, 4));
        s.push_str("),B(");
        s.push_str(&fmt_d(e.blue.x, 4));
        s.push(',');
        s.push_str(&fmt_d(e.blue.y, 4));
        s.push(',');
        s.push_str(&fmt_d(e.blue.z, 4));
        s.push(')');
        if encoding_gamma != 0.0 {
            s.push(')');
        }
    }
    if encoding_gamma != 0.0 {
        s.push('^');
        s.push_str(&fmt_d(encoding_gamma, 5));
    }
    s
}

/// What a `png_modification` does (its `modify_fn`).
#[derive(Clone, Copy, Debug)]
pub enum ModKind {
    Gama(i32),
    Chrm {
        wx: i32,
        wy: i32,
        rx: i32,
        ry: i32,
        gx: i32,
        gy: i32,
        bx: i32,
        by: i32,
    },
    Srgb(u8),
    Sbit(u8),
}

/// `png_modification`
#[derive(Clone, Copy, Debug)]
pub struct Modification {
    pub chunk: u32,
    /// `modify_fn`; `None` removes all matching chunks.
    pub kind: Option<ModKind>,
    pub add: u32,
    pub modified: bool,
    pub added: bool,
    pub removed: bool,
}

/// `png_modifier`
pub struct Modifier {
    pub this: Store,
    /// The head of the C list is the LAST element (new modifications are pushed in front).
    pub modifications: Vec<Modification>,
    pub state: ModifierState,
    pub bit_depth: u8,
    pub colour_type: u8,
    pub pending_len: u32,
    pub pending_chunk: u32,

    pub gammas: Vec<f64>,
    pub ngamma_tests: u32,
    pub current_gamma: f64,
    pub encodings: Vec<ColorEncoding>,
    pub current_encoding: Option<usize>,
    pub encoding_counter: u32,
    pub encoding_ignored: bool,
    pub repeat: bool,
    pub test_uses_encoding: bool,
    pub sbitlow: u8,

    pub maxout8: f64,
    pub maxabs8: f64,
    pub maxcalc8: f64,
    pub maxpc8: f64,
    pub maxout16: f64,
    pub maxabs16: f64,
    pub maxcalc16: f64,
    pub maxcalc_g: f64,
    pub maxpc16: f64,
    pub limit: f64,
    pub log8: f64,
    pub log16: f64,
    pub error_gray_2: f64,
    pub error_gray_4: f64,
    pub error_gray_8: f64,
    pub error_gray_16: f64,
    pub error_color_8: f64,
    pub error_color_16: f64,
    pub error_indexed: f64,

    pub use_update_info: i32,
    pub interlace_type: i32,
    pub test_standard: bool,
    pub test_size: bool,
    pub test_transform: bool,
    pub test_trns: bool,
    pub use_input_precision: bool,
    pub use_input_precision_sbit: bool,
    pub use_input_precision_16to8: bool,
    pub calculations_use_input_precision: bool,
    pub assume_16_bit_calculations: bool,
    pub test_gamma_threshold: bool,
    pub test_gamma_transform: bool,
    pub test_gamma_sbit: bool,
    pub test_gamma_scale16: bool,
    pub test_gamma_background: bool,
    pub test_gamma_alpha_mode: bool,
    pub test_gamma_expand16: bool,
    pub test_exhaustive: bool,
    pub test_lbg: bool,
    pub test_lbg_gamma_threshold: bool,
    pub test_lbg_gamma_transform: bool,
    pub test_lbg_gamma_sbit: bool,
    pub test_lbg_gamma_composition: bool,
    pub log: bool,

    pub flush: usize,
    pub buffer_count: usize,
    pub buffer_position: usize,
    pub buffer: [u8; 1024],
}

impl Modifier {
    /// `modifier_init`
    // C: pngvalid.c:modifier_init
    pub fn new() -> Modifier {
        Modifier {
            this: Store::new(),
            modifications: Vec::new(),
            state: ModifierState::Start,
            bit_depth: 0,
            colour_type: 0,
            pending_len: 0,
            pending_chunk: 0,
            gammas: Vec::new(),
            ngamma_tests: 0,
            current_gamma: 0.0,
            encodings: Vec::new(),
            current_encoding: None,
            encoding_counter: 0,
            encoding_ignored: false,
            repeat: false,
            test_uses_encoding: false,
            sbitlow: 1,
            maxout8: 0.0,
            maxabs8: 0.0,
            maxcalc8: 0.0,
            maxpc8: 0.0,
            maxout16: 0.0,
            maxabs16: 0.0,
            maxcalc16: 0.0,
            maxcalc_g: 0.0,
            maxpc16: 0.0,
            limit: 4e-3,
            log8: 0.0,
            log16: 0.0,
            error_gray_2: 0.0,
            error_gray_4: 0.0,
            error_gray_8: 0.0,
            error_gray_16: 0.0,
            error_color_8: 0.0,
            error_color_16: 0.0,
            error_indexed: 0.0,
            use_update_info: 0,
            interlace_type: PNG_INTERLACE_NONE,
            test_standard: false,
            test_size: false,
            test_transform: false,
            test_trns: true,
            use_input_precision: false,
            use_input_precision_sbit: false,
            use_input_precision_16to8: false,
            calculations_use_input_precision: false,
            assume_16_bit_calculations: false,
            test_gamma_threshold: false,
            test_gamma_transform: false,
            test_gamma_sbit: false,
            test_gamma_scale16: false,
            test_gamma_background: false,
            test_gamma_alpha_mode: false,
            test_gamma_expand16: false,
            test_exhaustive: false,
            test_lbg: true,
            test_lbg_gamma_threshold: true,
            test_lbg_gamma_transform: true,
            test_lbg_gamma_sbit: true,
            test_lbg_gamma_composition: true,
            log: false,
            flush: 0,
            buffer_count: 0,
            buffer_position: 0,
            buffer: [0; 1024],
        }
    }

    pub fn ngammas(&self) -> u32 {
        self.gammas.len() as u32
    }

    pub fn nencodings(&self) -> u32 {
        self.encodings.len() as u32
    }
}

impl Default for Modifier {
    fn default() -> Self {
        Modifier::new()
    }
}

/// The shared handle of the C `png_modifier *pm` (the embedded `png_store` is `pm.m().this`).
#[derive(Clone)]
pub struct Pm(pub Rc<RefCell<Modifier>>);

impl Pm {
    pub fn new() -> Pm {
        Pm(Rc::new(RefCell::new(Modifier::new())))
    }
    pub fn m(&self) -> RefMut<'_, Modifier> {
        self.0.borrow_mut()
    }
    pub fn r(&self) -> Ref<'_, Modifier> {
        self.0.borrow()
    }
}

impl Default for Pm {
    fn default() -> Self {
        Pm::new()
    }
}

/// `fail`: true if the test should be stopped now because it has already failed and is running silently.
// C: pngvalid.c:fail
pub fn fail(pm: &Pm) -> bool {
    let m = pm.r();
    !m.log
        && !m.this.verbose
        && (m.this.nerrors > 0 || (m.this.treat_warnings_as_errors && m.this.nwarnings > 0))
}

/// `digitize`
// C: pngvalid.c:digitize
pub fn digitize(mut value: f64, depth: i32, do_round: bool) -> f64 {
    let digitization_factor = (1u32 << depth) - 1;
    if value <= 0.0 {
        value = 0.0;
    } else if value >= 1.0 {
        value = 1.0;
    }
    value *= digitization_factor as f64;
    if do_round {
        value += 0.5;
    }
    value.floor() / digitization_factor as f64
}

// C: pngvalid.c:abserr
pub fn abserr(pm: &Modifier, in_depth: i32, out_depth: i32) -> f64 {
    if pm.assume_16_bit_calculations
        || (if pm.calculations_use_input_precision {
            in_depth
        } else {
            out_depth
        }) == 16
    {
        pm.maxabs16
    } else {
        pm.maxabs8
    }
}

// C: pngvalid.c:calcerr
pub fn calcerr(pm: &Modifier, in_depth: i32, out_depth: i32) -> f64 {
    if (if pm.calculations_use_input_precision {
        in_depth
    } else {
        out_depth
    }) == 16
    {
        pm.maxcalc16
    } else if pm.assume_16_bit_calculations {
        pm.maxcalc_g
    } else {
        pm.maxcalc8
    }
}

// C: pngvalid.c:pcerr
pub fn pcerr(pm: &Modifier, in_depth: i32, out_depth: i32) -> f64 {
    if pm.assume_16_bit_calculations
        || (if pm.calculations_use_input_precision {
            in_depth
        } else {
            out_depth
        }) == 16
    {
        pm.maxpc16 * 0.01
    } else {
        pm.maxpc8 * 0.01
    }
}

// C: pngvalid.c:outerr
pub fn outerr(pm: &Modifier, in_depth: i32, out_depth: i32) -> f64 {
    if out_depth == 2 {
        return 0.73182 - 0.5;
    }
    if out_depth == 4 {
        return 0.90644 - 0.5;
    }
    if (if pm.calculations_use_input_precision {
        in_depth
    } else {
        out_depth
    }) == 16
    {
        pm.maxout16
    } else if out_depth == 16 {
        pm.maxout8 * 257.0
    } else {
        pm.maxout8
    }
}

// C: pngvalid.c:outlog
pub fn outlog(pm: &Modifier, in_depth: i32, out_depth: i32) -> f64 {
    if out_depth <= 8 {
        if pm.log8 == 0.0 {
            return 256.0;
        }
        if out_depth < 8 {
            return pm.log8 / 255.0 * ((1 << out_depth) - 1) as f64;
        }
        return pm.log8;
    }
    if (if pm.calculations_use_input_precision {
        in_depth
    } else {
        out_depth
    }) == 16
    {
        if pm.log16 == 0.0 {
            return 65536.0;
        }
        return pm.log16;
    }
    if pm.log8 == 0.0 {
        return 65536.0;
    }
    pm.log8 * 257.0
}

// C: pngvalid.c:output_quantization_factor
pub fn output_quantization_factor(pm: &Modifier, in_depth: i32, out_depth: i32) -> i32 {
    if out_depth == 16 && in_depth != 16 && pm.calculations_use_input_precision {
        257
    } else {
        1
    }
}

/// `modification_init` + insertion at the head of the list.
pub fn modification_add(pm: &mut Modifier, chunk: u32, kind: Option<ModKind>, add: u32) {
    pm.modifications.push(Modification {
        chunk,
        kind,
        add,
        modified: false,
        added: false,
        removed: false,
    });
}

/// `modification_reset` for every modification of the list.
pub fn modification_reset_all(pm: &mut Modifier) {
    for md in pm.modifications.iter_mut() {
        md.modified = false;
        md.added = false;
        md.removed = false;
    }
}

/// `modifier_current_encoding`
// C: pngvalid.c:modifier_current_encoding
pub fn modifier_current_encoding(pm: &Modifier) -> ColorEncoding {
    let mut ce = match pm.current_encoding {
        Some(i) => pm.encodings[i],
        None => ColorEncoding::default(),
    };
    ce.gamma = pm.current_gamma;
    ce
}

/// `safecat_current_encoding`
// C: pngvalid.c:safecat_current_encoding
pub fn fmt_current_encoding(pm: &Modifier) -> String {
    let mut s = fmt_color_encoding(
        pm.current_encoding.map(|i| &pm.encodings[i]),
        pm.current_gamma,
    );
    if pm.encoding_ignored {
        s.push_str("[overridden]");
    }
    s
}

// C: pngvalid.c:modifier_total_encodings
pub fn modifier_total_encodings(pm: &Modifier) -> u32 {
    1 + pm.ngammas()
        + pm.nencodings()
        + (if pm.bit_depth == 16 || pm.assume_16_bit_calculations {
            pm.nencodings()
        } else {
            0
        })
}

// C: pngvalid.c:modifier_encoding_iterate
pub fn modifier_encoding_iterate(pm: &mut Modifier) {
    if !pm.repeat && pm.test_uses_encoding {
        if pm.test_exhaustive {
            pm.encoding_counter += 1;
            if pm.encoding_counter >= modifier_total_encodings(pm) {
                pm.encoding_counter = 0;
            }
        } else if pm.encoding_counter == 0 {
            pm.encoding_counter = random_mod(modifier_total_encodings(pm) - 1) + 1;
        } else {
            pm.encoding_counter = 0;
        }
        if pm.encoding_counter > 0 {
            pm.repeat = true;
        }
    } else if !pm.repeat {
        pm.encoding_counter = 0;
    }
}

/// `modifier_reset`
// C: pngvalid.c:modifier_reset
pub fn modifier_reset(pm: &Pm) {
    store_read_reset(pm, None);
    let mut m = pm.m();
    m.limit = 4e-3;
    m.pending_len = 0;
    m.pending_chunk = 0;
    m.flush = 0;
    m.buffer_count = 0;
    m.buffer_position = 0;
    m.modifications.clear();
    m.state = ModifierState::Start;
    modifier_encoding_iterate(&mut m);
    m.test_uses_encoding = false;
    m.current_gamma = 0.0;
    m.current_encoding = None;
    m.encoding_ignored = false;
    m.bit_depth = 0;
    m.colour_type = 0;
}

/// `modifier_set_encoding`
// C: pngvalid.c:modifier_set_encoding
pub fn modifier_set_encoding(pm: &mut Modifier) {
    pm.current_gamma = 0.0;
    pm.current_encoding = None;
    pm.encoding_ignored = false;
    if pm.encoding_counter > 0 {
        if pm.encoding_counter <= pm.ngammas() {
            pm.current_gamma = 1.0 / pm.gammas[(pm.encoding_counter - 1) as usize];
        } else {
            let mut i = pm.encoding_counter - pm.ngammas();
            if i >= pm.nencodings() {
                i %= pm.nencodings();
                pm.current_gamma = 1.0;
            } else {
                pm.current_gamma = pm.encodings[i as usize].gamma;
            }
            pm.current_encoding = Some(i as usize);
        }
    }
}

// C: pngvalid.c:modifier_color_encoding_is_sRGB
pub fn modifier_color_encoding_is_srgb(pm: &Modifier) -> bool {
    match pm.current_encoding {
        Some(0) => pm.encodings[0].gamma == pm.current_gamma,
        _ => false,
    }
}

// C: pngvalid.c:modifier_color_encoding_is_set
pub fn modifier_color_encoding_is_set(pm: &Modifier) -> bool {
    pm.current_gamma != 0.0
}

// C: pngvalid.c:modifier_crc
pub fn modifier_crc(buffer: &mut [u8]) {
    let datalen = get_u32(buffer) as usize;
    let crc = rs_zlib::crc32(0, &buffer[4..4 + datalen + 4]);
    put_u32(&mut buffer[datalen + 8..], crc);
}

// C: pngvalid.c:modifier_setbuffer
pub fn modifier_setbuffer(pm: &mut Modifier) {
    modifier_crc(&mut pm.buffer);
    pm.buffer_count = get_u32(&pm.buffer) as usize + 12;
    pm.buffer_position = 0;
}

/// The `modify_fn` of a modification; returns true if the chunk was modified/added (the buffer is filled in).
// C: pngvalid.c:gama_modify, chrm_modify, srgb_modify, sbit_modify
pub fn modify(pm: &mut Modifier, kind: ModKind, add: bool) -> R<bool> {
    match kind {
        ModKind::Gama(gamma) => {
            put_u32(&mut pm.buffer, 4);
            put_u32(&mut pm.buffer[4..], CHUNK_GAMA);
            put_u32(&mut pm.buffer[8..], gamma as u32);
            Ok(true)
        }
        ModKind::Chrm {
            wx,
            wy,
            rx,
            ry,
            gx,
            gy,
            bx,
            by,
        } => {
            put_u32(&mut pm.buffer, 32);
            put_u32(&mut pm.buffer[4..], CHUNK_CHRM);
            put_u32(&mut pm.buffer[8..], wx as u32);
            put_u32(&mut pm.buffer[12..], wy as u32);
            put_u32(&mut pm.buffer[16..], rx as u32);
            put_u32(&mut pm.buffer[20..], ry as u32);
            put_u32(&mut pm.buffer[24..], gx as u32);
            put_u32(&mut pm.buffer[28..], gy as u32);
            put_u32(&mut pm.buffer[32..], bx as u32);
            put_u32(&mut pm.buffer[36..], by as u32);
            Ok(true)
        }
        ModKind::Srgb(intent) => {
            put_u32(&mut pm.buffer, 1);
            put_u32(&mut pm.buffer[4..], CHUNK_SRGB);
            pm.buffer[8] = intent;
            Ok(true)
        }
        ModKind::Sbit(sbit) => {
            if pm.bit_depth > sbit {
                let mut cb: usize = match pm.colour_type {
                    0 => 1,
                    2 | 3 => 3,
                    4 => 2,
                    6 => 4,
                    _ => return Err("unexpected colour type in sBIT modification".into()),
                };
                put_u32(&mut pm.buffer, cb as u32);
                put_u32(&mut pm.buffer[4..], CHUNK_SBIT);
                while cb > 0 {
                    cb -= 1;
                    pm.buffer[8 + cb] = sbit;
                }
                Ok(true)
            } else if !add {
                pm.buffer_count = 0;
                pm.buffer_position = 0;
                Ok(true)
            } else {
                Ok(false)
            }
        }
    }
}

/// `gama_modification_init`
// C: pngvalid.c:gama_modification_init
pub fn gama_modification_init(pm: &mut Modifier, gammad: f64) {
    let g = fix(gammad);
    modification_add(pm, CHUNK_GAMA, Some(ModKind::Gama(g)), CHUNK_PLTE);
}

/// `chrm_modification_init`
// C: pngvalid.c:chrm_modification_init
pub fn chrm_modification_init(pm: &mut Modifier, encoding: &ColorEncoding) {
    let white = white_point(encoding);
    let kind = ModKind::Chrm {
        wx: fix(chromaticity_x(white)),
        wy: fix(chromaticity_y(white)),
        rx: fix(chromaticity_x(encoding.red)),
        ry: fix(chromaticity_y(encoding.red)),
        gx: fix(chromaticity_x(encoding.green)),
        gy: fix(chromaticity_y(encoding.green)),
        bx: fix(chromaticity_x(encoding.blue)),
        by: fix(chromaticity_y(encoding.blue)),
    };
    modification_add(pm, CHUNK_CHRM, Some(kind), CHUNK_PLTE);
}

/// `srgb_modification_init` (note: the C code registers the modification under CHUNK_sBIT)
// C: pngvalid.c:srgb_modification_init
pub fn srgb_modification_init(pm: &mut Modifier, intent: u8) {
    if intent <= 3 {
        modification_add(pm, CHUNK_SBIT, Some(ModKind::Srgb(intent)), CHUNK_PLTE);
    } else {
        modification_add(pm, CHUNK_SBIT, None, 0);
    }
}

/// `sbit_modification_init`
// C: pngvalid.c:sbit_modification_init
pub fn sbit_modification_init(pm: &mut Modifier, sbit: u8) {
    modification_add(pm, CHUNK_SBIT, Some(ModKind::Sbit(sbit)), CHUNK_PLTE);
}

/// `modifier_read_imp`: fill `pb` from the stored file, applying the modifications.
// C: pngvalid.c:modifier_read_imp
pub fn modifier_read_imp(pm: &mut Modifier, pb: &mut [u8]) -> R<()> {
    const SIGN: [u8; 8] = [137, 80, 78, 71, 13, 10, 26, 10];
    let mut p = 0usize;
    let mut st = pb.len();
    while st > 0 {
        if pm.buffer_position >= pm.buffer_count {
            match pm.state {
                ModifierState::Start => {
                    store_read_chunk(&mut pm.this, &mut pm.buffer[..8], 8, 8)?;
                    pm.buffer_count = 8;
                    pm.buffer_position = 0;
                    if pm.buffer[..8] != SIGN {
                        return Err("invalid PNG file signature".into());
                    }
                    pm.state = ModifierState::Signature;
                }
                ModifierState::Signature => {
                    store_read_chunk(&mut pm.this, &mut pm.buffer[..25], 25, 25)?;
                    pm.buffer_count = 13 + 12;
                    pm.buffer_position = 0;
                    if get_u32(&pm.buffer) != 13 || get_u32(&pm.buffer[4..]) != CHUNK_IHDR {
                        return Err("invalid IHDR".into());
                    }
                    for i in (0..pm.modifications.len()).rev() {
                        let md = pm.modifications[i];
                        if md.chunk == CHUNK_IHDR {
                            if let Some(k) = md.kind {
                                if modify(pm, k, false)? {
                                    pm.modifications[i].modified = true;
                                    modifier_setbuffer(pm);
                                }
                            }
                        }
                    }
                    pm.bit_depth = pm.buffer[8 + 8];
                    pm.colour_type = pm.buffer[8 + 8 + 1];
                    pm.state = ModifierState::Ihdr;
                    pm.flush = 0;
                }
                ModifierState::Ihdr => 'sw: {
                    let mut cb = pm.flush;
                    if cb > 0 {
                        if cb > st {
                            cb = st;
                        }
                        pm.flush -= cb;
                        store_read_chunk(&mut pm.this, &mut pb[p..p + cb], cb, cb)?;
                        p += cb;
                        st -= cb;
                        if st == 0 {
                            return Ok(());
                        }
                    }

                    if pm.pending_chunk != 0 {
                        let (pl, pc) = (pm.pending_len, pm.pending_chunk);
                        put_u32(&mut pm.buffer, pl);
                        put_u32(&mut pm.buffer[4..], pc);
                        pm.pending_len = 0;
                        pm.pending_chunk = 0;
                    } else {
                        store_read_chunk(&mut pm.this, &mut pm.buffer[..8], 8, 8)?;
                    }

                    pm.buffer_count = 8;
                    pm.buffer_position = 0;

                    let len = get_u32(&pm.buffer);
                    let chunk = get_u32(&pm.buffer[4..]);

                    if chunk == CHUNK_PLTE || chunk == CHUNK_IDAT || chunk == CHUNK_IEND {
                        let mut found = false;
                        for i in (0..pm.modifications.len()).rev() {
                            let md = pm.modifications[i];
                            if (md.add == chunk || (md.add == CHUNK_PLTE && chunk == CHUNK_IDAT))
                                && md.kind.is_some()
                                && !md.modified
                                && !md.added
                            {
                                pm.modifications[i].added = true;
                                if modify(pm, md.kind.unwrap(), true)? {
                                    if pm.buffer_count > 0 {
                                        modifier_setbuffer(pm);
                                    } else {
                                        pm.buffer_position = 0;
                                        pm.modifications[i].removed = true;
                                    }
                                    pm.pending_len = len;
                                    pm.pending_chunk = chunk;
                                    found = true;
                                    break;
                                }
                            }
                        }
                        if found {
                            break 'sw;
                        }
                    }

                    if (len as usize).wrapping_add(12) <= pm.buffer.len() {
                        let s = len as usize + 12 - pm.buffer_count;
                        let bc = pm.buffer_count;
                        store_read_chunk(&mut pm.this, &mut pm.buffer[bc..bc + s], s, s)?;
                        pm.buffer_count = len as usize + 12;

                        for i in (0..pm.modifications.len()).rev() {
                            let md = pm.modifications[i];
                            if md.chunk == chunk {
                                match md.kind {
                                    None => {
                                        pm.buffer_count = 0;
                                        pm.buffer_position = 0;
                                        pm.modifications[i].removed = true;
                                        break;
                                    }
                                    Some(k) => {
                                        if modify(pm, k, false)? {
                                            pm.modifications[i].modified = true;
                                            if pm.buffer_count == 0 {
                                                pm.buffer_position = 0;
                                                break;
                                            }
                                            modifier_setbuffer(pm);
                                        }
                                    }
                                }
                            }
                        }
                    } else {
                        pm.flush = (len as usize)
                            .wrapping_add(12)
                            .wrapping_sub(pm.buffer_count);
                    }
                }
            }
        }

        let mut cb = pm.buffer_count - pm.buffer_position;
        if cb > st {
            cb = st;
        }
        pb[p..p + cb].copy_from_slice(&pm.buffer[pm.buffer_position..pm.buffer_position + cb]);
        st -= cb;
        p += cb;
        pm.buffer_position += cb;
    }
    Ok(())
}

/// `modifier_progressive_read`
// C: pngvalid.c:modifier_progressive_read
pub fn modifier_progressive_read(pm: &Pm, pp: &mut Png, pi: &mut Info) -> Result<()> {
    {
        let m = pm.r();
        if m.this.pread != pid(pp) || m.this.current.is_none() || !m.this.next {
            drop(m);
            return Err(pp.error("store state damaged (progressive)"));
        }
    }
    thread_local! { static NOISE: Cell<u32> = const { Cell::new(1) }; }
    loop {
        let mut buffer = [0u8; 512];
        let cb;
        {
            let mut m = pm.m();
            let mut noise = NOISE.with(|c| c.get());
            noise = (noise << 9) | ((noise ^ (noise >> (9 - 5))) & 0x1ff);
            NOISE.with(|c| c.set(noise));
            let mut c = (noise & 0x1ff) as usize;
            let mut cb_avail = store_read_buffer_avail(&m.this);
            if m.buffer_count > m.buffer_position {
                cb_avail += m.buffer_count - m.buffer_position;
            }
            if c > cb_avail {
                if cb_avail == 0 {
                    break;
                }
                c = cb_avail;
            }
            if let Err(msg) = modifier_read_imp(&mut m, &mut buffer[..c]) {
                drop(m);
                return Err(pp.error(msg));
            }
            cb = c;
        }
        pp.process_data(pi, &buffer[..cb])?;
    }
    let bad = {
        let m = pm.r();
        let cur = m
            .this
            .current
            .map(|c| m.this.saved[c].data.len())
            .unwrap_or(0);
        m.buffer_count > m.buffer_position || m.this.readpos < cur
    };
    if bad {
        return Err(pp.error("progressive read implementation error"));
    }
    Ok(())
}

/// `set_modifier_for_read`
// C: pngvalid.c:set_modifier_for_read
pub fn set_modifier_for_read(pm: &Pm, id: u32, name: &str) -> Result<Rh> {
    {
        let mut m = pm.m();
        m.state = ModifierState::Start;
        m.bit_depth = 0;
        m.colour_type = 255;
        m.pending_len = 0;
        m.pending_chunk = 0;
        m.flush = 0;
        m.buffer_count = 0;
        m.buffer_position = 0;
    }
    set_store_for_read(pm, id, name, true)
}
