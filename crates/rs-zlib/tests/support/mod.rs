// Differential-test support: builds the ORIGINAL zlib 1.3.1 C code plus `zdrv.c` (a script interpreter over z_stream /
// gzFile slots) with gcc once per target directory, and executes the same script against rs-zlib so the two result
// streams can be compared byte for byte. Everything is std only (the C side is reached through a child process).
#![allow(dead_code)]
use rs_zlib::*;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::OnceLock;

// ---- opcodes (see zdrv.c)
pub const DINIT: u8 = 1;
pub const DDEFL: u8 = 2;
pub const DPARAMS: u8 = 3;
pub const DSETDICT: u8 = 4;
pub const DGETDICT: u8 = 5;
pub const DTUNE: u8 = 6;
pub const DPRIME: u8 = 7;
pub const DRESET: u8 = 8;
pub const DRESETKEEP: u8 = 9;
pub const DBOUND: u8 = 10;
pub const DPENDING: u8 = 11;
pub const DCOPY: u8 = 12;
pub const DEND: u8 = 13;
pub const DSETHEADER: u8 = 14;
pub const IINIT: u8 = 20;
pub const IINFL: u8 = 21;
pub const ISETDICT: u8 = 22;
pub const IGETDICT: u8 = 23;
pub const ISYNC: u8 = 24;
pub const IRESET: u8 = 25;
pub const IRESET2: u8 = 26;
pub const IPRIME: u8 = 27;
pub const IMARK: u8 = 28;
pub const ICODES: u8 = 29;
pub const IVALIDATE: u8 = 30;
pub const ISYNCPT: u8 = 31;
pub const ICOPY: u8 = 32;
pub const IEND: u8 = 33;
pub const IGETHEADER: u8 = 34;
pub const IHDRDUMP: u8 = 35;
pub const IUNDERMINE: u8 = 36;
pub const CRC32: u8 = 40;
pub const ADLER32: u8 = 41;
pub const CRC32_COMBINE: u8 = 42;
pub const ADLER32_COMBINE: u8 = 43;
pub const CRC32_COMBINE_GEN: u8 = 44;
pub const CRC32_COMBINE_OP: u8 = 45;
pub const CRC32_Z: u8 = 46;
pub const ADLER32_Z: u8 = 47;
pub const COMPRESS2: u8 = 50;
pub const UNCOMPRESS2: u8 = 51;
pub const COMPRESSBOUND: u8 = 52;
pub const INFBACK: u8 = 53;
pub const FLAGS: u8 = 54;
pub const ZERROR: u8 = 55;
pub const GZOPEN: u8 = 60;
pub const GZWRITE: u8 = 61;
pub const GZREAD: u8 = 62;
pub const GZPUTC: u8 = 63;
pub const GZPUTS: u8 = 64;
pub const GZPRINTF: u8 = 65;
pub const GZFLUSH: u8 = 66;
pub const GZSETPARAMS: u8 = 67;
pub const GZSEEK: u8 = 68;
pub const GZTELL: u8 = 69;
pub const GZOFFSET: u8 = 70;
pub const GZEOF: u8 = 71;
pub const GZDIRECT: u8 = 72;
pub const GZGETC: u8 = 73;
pub const GZUNGETC: u8 = 74;
pub const GZGETS: u8 = 75;
pub const GZREWIND: u8 = 76;
pub const GZBUFFER: u8 = 77;
pub const GZCLOSE: u8 = 78;
pub const GZCLOSE_R: u8 = 79;
pub const GZCLOSE_W: u8 = 80;
pub const GZCLEARERR: u8 = 81;
pub const GZFREAD: u8 = 82;
pub const GZFWRITE: u8 = 83;

#[derive(Clone, Debug)]
pub struct Op {
    pub code: u8,
    pub slot: u8,
    pub a: [i64; 6],
    pub blob: Vec<u8>,
}

impl Op {
    pub fn new(code: u8, slot: u8, a: &[i64], blob: &[u8]) -> Op {
        let mut aa = [0i64; 6];
        aa[..a.len()].copy_from_slice(a);
        Op {
            code,
            slot,
            a: aa,
            blob: blob.to_vec(),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Resp {
    pub ret: i64,
    pub extra: Vec<i64>,
    pub data: Vec<u8>,
    pub msg: String,
}

pub fn encode(ops: &[Op]) -> Vec<u8> {
    let mut v = Vec::new();
    for op in ops {
        v.push(op.code);
        v.push(op.slot);
        for a in op.a {
            v.extend_from_slice(&a.to_le_bytes());
        }
        v.extend_from_slice(&(op.blob.len() as u32).to_le_bytes());
        v.extend_from_slice(&op.blob);
    }
    v
}

fn decode(mut b: &[u8]) -> Vec<Resp> {
    fn i64_(b: &mut &[u8]) -> i64 {
        let v = i64::from_le_bytes(b[..8].try_into().unwrap());
        *b = &b[8..];
        v
    }
    fn u32_(b: &mut &[u8]) -> u32 {
        let v = u32::from_le_bytes(b[..4].try_into().unwrap());
        *b = &b[4..];
        v
    }
    let mut out = Vec::new();
    while !b.is_empty() {
        let ret = i64_(&mut b);
        let n = u32_(&mut b);
        let extra = (0..n).map(|_| i64_(&mut b)).collect();
        let dl = u32_(&mut b) as usize;
        let data = b[..dl].to_vec();
        b = &b[dl..];
        let ml = u32_(&mut b) as usize;
        let msg = String::from_utf8_lossy(&b[..ml]).into_owned();
        b = &b[ml..];
        out.push(Resp {
            ret,
            extra,
            data,
            msg,
        });
    }
    out
}

// ---- the C oracle driver

pub fn oracle_dir_pub() -> PathBuf {
    oracle_dir()
}

fn oracle_dir() -> PathBuf {
    if let Ok(d) = std::env::var("ZLIB_ORACLE_DIR") {
        return PathBuf::from(d);
    }
    let home = std::env::var("HOME").unwrap_or_default();
    let p = PathBuf::from(home).join("curiva/libpng-rs/oracle/zlib");
    if p.join("zlib.h").exists() {
        return p;
    }
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../oracle/zlib")
}

const C_FILES: &[&str] = &[
    "adler32.c",
    "crc32.c",
    "deflate.c",
    "infback.c",
    "inffast.c",
    "inflate.c",
    "inftrees.c",
    "trees.c",
    "zutil.c",
    "compress.c",
    "uncompr.c",
    "gzclose.c",
    "gzlib.c",
    "gzread.c",
    "gzwrite.c",
];

/// Builds (once) and returns the path of the C driver executable.
pub fn driver() -> &'static Path {
    static DRV: OnceLock<PathBuf> = OnceLock::new();
    DRV.get_or_init(|| {
        let o = oracle_dir();
        assert!(
            o.join("zlib.h").exists(),
            "zlib oracle not found at {} (set ZLIB_ORACLE_DIR; see `cargo xtask fetch-oracle`)",
            o.display()
        );
        let tmp = PathBuf::from(env!("CARGO_TARGET_TMPDIR"));
        std::fs::create_dir_all(&tmp).unwrap();
        let exe = tmp.join("zdrv");
        let src = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/support/zdrv.c");
        let newest_src = std::fs::metadata(&src).unwrap().modified().unwrap();
        let fresh = std::fs::metadata(&exe)
            .and_then(|m| m.modified())
            .map(|t| t >= newest_src)
            .unwrap_or(false);
        if !fresh {
            let part = tmp.join(format!("zdrv.{}", std::process::id()));
            let mut cmd = Command::new("gcc");
            cmd.args([
                "-O2",
                "-D_LARGEFILE64_SOURCE=1",
                "-DHAVE_UNISTD_H",
                "-w",
                "-I",
            ])
            .arg(&o)
            .arg("-o")
            .arg(&part)
            .arg(&src);
            for f in C_FILES {
                cmd.arg(o.join(f));
            }
            let st = cmd
                .status()
                .expect("gcc not found (needed to build the zlib C oracle)");
            assert!(st.success(), "building the zlib oracle driver failed");
            std::fs::rename(&part, &exe).unwrap();
        }
        exe
    })
}

pub fn run_c(ops: &[Op]) -> Vec<Resp> {
    let mut child = Command::new(driver())
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    let req = encode(ops);
    let mut stdin = child.stdin.take().unwrap();
    let t = std::thread::spawn(move || {
        let _ = stdin.write_all(&req);
    });
    let out = child.wait_with_output().unwrap();
    t.join().unwrap();
    assert!(out.status.success(), "zdrv failed: {:?}", out.status);
    let r = decode(&out.stdout);
    assert_eq!(
        r.len(),
        ops.len(),
        "driver returned {} responses for {} ops",
        r.len(),
        ops.len()
    );
    r
}

// ---- the Rust executor

fn ru32(b: &mut &[u8]) -> u32 {
    let v = u32::from_le_bytes(b[..4].try_into().unwrap());
    *b = &b[4..];
    v
}

fn parse_header(blob: &[u8]) -> GzHeader {
    let mut p = blob;
    let text = i32::from_le_bytes(p[..4].try_into().unwrap());
    let time = u64::from_le_bytes(p[4..12].try_into().unwrap());
    let xflags = i32::from_le_bytes(p[12..16].try_into().unwrap());
    let os = i32::from_le_bytes(p[16..20].try_into().unwrap());
    let hcrc = i32::from_le_bytes(p[20..24].try_into().unwrap());
    p = &p[24..];
    let mut parts: Vec<Option<Vec<u8>>> = Vec::new();
    for _ in 0..3 {
        let present = p[0] != 0;
        p = &p[1..];
        let n = ru32(&mut p) as usize;
        parts.push(if present { Some(p[..n].to_vec()) } else { None });
        p = &p[n..];
    }
    let extra_len = parts[0].as_ref().map_or(0, |e| e.len() as u32);
    GzHeader {
        text,
        time,
        xflags,
        os,
        hcrc,
        extra: parts[0].take(),
        extra_len,
        name: parts[1].take(),
        comment: parts[2].take(),
        ..Default::default()
    }
}

fn hdr_dump(h: &GzHeader) -> Vec<u8> {
    let mut d = Vec::new();
    for v in [
        h.text as i64,
        h.time as i64,
        h.xflags as i64,
        h.os as i64,
        h.hcrc as i64,
        h.done as i64,
        h.extra_len as i64,
    ] {
        d.extend_from_slice(&v.to_le_bytes());
    }
    // C: min(extra_len, extra_max) bytes of the (zero-initialised) extra buffer
    let en = if h.extra.is_some() {
        h.extra_len.min(h.extra_max) as usize
    } else {
        0
    };
    d.extend_from_slice(&(en as u32).to_le_bytes());
    let mut ex = h.extra.clone().unwrap_or_default();
    ex.resize(en.max(ex.len()), 0);
    d.extend_from_slice(&ex[..en]);
    for (s, max) in [(&h.name, h.name_max), (&h.comment, h.comm_max)] {
        let v: Vec<u8> = match s {
            None => Vec::new(),
            Some(v) => v
                .iter()
                .copied()
                .take(max as usize)
                .take_while(|&c| c != 0)
                .collect(),
        };
        d.extend_from_slice(&(v.len() as u32).to_le_bytes());
        d.extend_from_slice(&v);
    }
    d
}

fn stream_extra(
    consumed: usize,
    produced: usize,
    ti: u64,
    to: u64,
    adler: u64,
    dt: i32,
) -> Vec<i64> {
    vec![
        consumed as i64,
        produced as i64,
        ti as i64,
        to as i64,
        adler as i64,
        dt as i64,
    ]
}

const NS: usize = 16;

/// The Rust side of the script interpreter: the slot tables of `zdrv.c`, executing one op at a time (the
/// differential tests plan adaptive op sequences by running a machine alongside).
pub struct RsMachine {
    ds: Vec<Option<Deflater>>,
    is: Vec<Option<Inflater>>,
    gzs: Vec<Option<GzFile>>,
    ihdr_max: Vec<(u32, u32, u32)>,
}

impl Default for RsMachine {
    fn default() -> Self {
        Self::new()
    }
}

pub fn run_rs(ops: &[Op]) -> Vec<Resp> {
    let mut m = RsMachine::new();
    ops.iter().map(|op| m.step(op)).collect()
}

impl RsMachine {
    pub fn new() -> RsMachine {
        RsMachine {
            ds: (0..NS).map(|_| None).collect(),
            is: (0..NS).map(|_| None).collect(),
            gzs: (0..NS).map(|_| None).collect(),
            ihdr_max: vec![(0, 0, 0); NS],
        }
    }

    pub fn step(&mut self, op: &Op) -> Resp {
        let r = |ret: i64, extra: Vec<i64>, data: Vec<u8>, msg: String| Resp {
            ret,
            extra,
            data,
            msg,
        };
        let slot = op.slot as usize % NS;
        let a = op.a;
        let blob = &op.blob[..];
        match op.code {
            DINIT => match Deflater::new(
                a[0] as i32,
                a[1] as i32,
                a[2] as i32,
                a[3] as i32,
                a[4] as i32,
            ) {
                Ok(d) => {
                    self.ds[slot] = Some(d);
                    r(0, vec![], vec![], String::new())
                }
                Err(e) => r(e as i64, vec![], vec![], String::new()),
            },
            DDEFL => {
                let d = self.ds[slot].as_mut().unwrap();
                let mut o = vec![0u8; a[0] as u32 as usize];
                let (ret, ci, co) = d.deflate(blob, &mut o, a[1] as i32);
                o.truncate(co);
                r(
                    ret as i64,
                    stream_extra(
                        ci,
                        co,
                        d.total_in(),
                        d.total_out(),
                        d.adler(),
                        d.data_type(),
                    ),
                    o,
                    d.msg().unwrap_or_default(),
                )
            }
            DPARAMS => {
                let d = self.ds[slot].as_mut().unwrap();
                let mut o = vec![0u8; a[2] as u32 as usize];
                let (ret, ci, co) = d.params(a[0] as i32, a[1] as i32, blob, &mut o);
                o.truncate(co);
                r(
                    ret as i64,
                    stream_extra(
                        ci,
                        co,
                        d.total_in(),
                        d.total_out(),
                        d.adler(),
                        d.data_type(),
                    ),
                    o,
                    d.msg().unwrap_or_default(),
                )
            }
            DSETDICT => {
                let d = self.ds[slot].as_mut().unwrap();
                let ret = d.set_dictionary(blob);
                r(
                    ret as i64,
                    vec![d.adler() as i64],
                    vec![],
                    d.msg().unwrap_or_default(),
                )
            }
            DGETDICT => {
                let (ret, v) = self.ds[slot].as_mut().unwrap().get_dictionary();
                r(ret as i64, vec![], v, String::new())
            }
            DTUNE => r(
                self.ds[slot].as_mut().unwrap().tune(
                    a[0] as i32,
                    a[1] as i32,
                    a[2] as i32,
                    a[3] as i32,
                ) as i64,
                vec![],
                vec![],
                String::new(),
            ),
            DPRIME => r(
                self.ds[slot]
                    .as_mut()
                    .unwrap()
                    .prime(a[0] as i32, a[1] as i32) as i64,
                vec![],
                vec![],
                String::new(),
            ),
            DRESET => r(
                self.ds[slot].as_mut().unwrap().reset() as i64,
                vec![],
                vec![],
                String::new(),
            ),
            DRESETKEEP => r(
                self.ds[slot].as_mut().unwrap().reset_keep() as i64,
                vec![],
                vec![],
                String::new(),
            ),
            DBOUND => r(
                0,
                vec![self.ds[slot].as_ref().unwrap().bound(a[0] as u64) as i64],
                vec![],
                String::new(),
            ),
            DPENDING => {
                let (ret, p, b) = self.ds[slot].as_ref().unwrap().pending();
                r(ret as i64, vec![p as i64, b as i64], vec![], String::new())
            }
            DCOPY => match self.ds[slot].as_ref().unwrap().copy() {
                Ok(c) => {
                    self.ds[a[0] as usize % NS] = Some(c);
                    r(0, vec![], vec![], String::new())
                }
                Err(e) => r(e as i64, vec![], vec![], String::new()),
            },
            DEND => {
                let d = self.ds[slot].take().unwrap();
                r(d.end() as i64, vec![], vec![], String::new())
            }
            DSETHEADER => r(
                self.ds[slot]
                    .as_mut()
                    .unwrap()
                    .set_header(parse_header(blob)) as i64,
                vec![],
                vec![],
                String::new(),
            ),
            IINIT => match Inflater::new(a[0] as i32) {
                Ok(i) => {
                    self.is[slot] = Some(i);
                    r(0, vec![], vec![], String::new())
                }
                Err(e) => r(e as i64, vec![], vec![], String::new()),
            },
            IINFL => {
                let i = self.is[slot].as_mut().unwrap();
                let mut o = vec![0u8; a[0] as u32 as usize];
                let (ret, ci, co) = i.inflate(blob, &mut o, a[1] as i32);
                o.truncate(co);
                r(
                    ret as i64,
                    stream_extra(
                        ci,
                        co,
                        i.total_in(),
                        i.total_out(),
                        i.adler(),
                        i.data_type(),
                    ),
                    o,
                    i.msg().unwrap_or_default(),
                )
            }
            ISETDICT => {
                let i = self.is[slot].as_mut().unwrap();
                let ret = i.set_dictionary(blob);
                r(ret as i64, vec![], vec![], i.msg().unwrap_or_default())
            }
            IGETDICT => {
                let i = self.is[slot].as_mut().unwrap();
                let (ret, v) = i.get_dictionary(32768);
                r(
                    ret as i64,
                    vec![i.dictionary_length() as i64],
                    v,
                    String::new(),
                )
            }
            ISYNC => {
                let i = self.is[slot].as_mut().unwrap();
                let (ret, used) = i.sync(blob);
                r(
                    ret as i64,
                    vec![used as i64, i.total_in() as i64],
                    vec![],
                    i.msg().unwrap_or_default(),
                )
            }
            IRESET => r(
                self.is[slot].as_mut().unwrap().reset() as i64,
                vec![],
                vec![],
                String::new(),
            ),
            IRESET2 => r(
                self.is[slot].as_mut().unwrap().reset2(a[0] as i32) as i64,
                vec![],
                vec![],
                String::new(),
            ),
            IPRIME => r(
                self.is[slot]
                    .as_mut()
                    .unwrap()
                    .prime(a[0] as i32, a[1] as i32) as i64,
                vec![],
                vec![],
                String::new(),
            ),
            IMARK => r(
                0,
                vec![self.is[slot].as_mut().unwrap().mark()],
                vec![],
                String::new(),
            ),
            ICODES => r(
                0,
                vec![self.is[slot].as_mut().unwrap().codes_used() as i64],
                vec![],
                String::new(),
            ),
            IVALIDATE => r(
                self.is[slot].as_mut().unwrap().validate(a[0] as i32) as i64,
                vec![],
                vec![],
                String::new(),
            ),
            ISYNCPT => r(
                self.is[slot].as_mut().unwrap().sync_point() as i64,
                vec![],
                vec![],
                String::new(),
            ),
            ICOPY => match self.is[slot].as_mut().unwrap().copy() {
                Ok(c) => {
                    self.is[a[0] as usize % NS] = Some(c);
                    r(0, vec![], vec![], String::new())
                }
                Err(e) => r(e as i64, vec![], vec![], String::new()),
            },
            IEND => r(
                self.is[slot].take().unwrap().end() as i64,
                vec![],
                vec![],
                String::new(),
            ),
            IGETHEADER => {
                self.ihdr_max[slot] = (a[0] as u32, a[1] as u32, a[2] as u32);
                let h = GzHeader {
                    extra: Some(Vec::new()),
                    extra_max: a[0] as u32,
                    name: Some(Vec::new()),
                    name_max: a[1] as u32,
                    comment: Some(Vec::new()),
                    comm_max: a[2] as u32,
                    ..Default::default()
                };
                r(
                    self.is[slot].as_mut().unwrap().get_header(h) as i64,
                    vec![],
                    vec![],
                    String::new(),
                )
            }
            IHDRDUMP => {
                let h = self.is[slot].as_ref().unwrap().header().cloned().unwrap();
                r(0, vec![], hdr_dump(&h), String::new())
            }
            IUNDERMINE => r(
                self.is[slot].as_mut().unwrap().undermine(a[0] as i32) as i64,
                vec![],
                vec![],
                String::new(),
            ),
            CRC32 => r(
                crc32(a[0] as u32, blob) as i64,
                vec![],
                vec![],
                String::new(),
            ),
            ADLER32 => r(
                adler32(a[0] as u32, blob) as i64,
                vec![],
                vec![],
                String::new(),
            ),
            CRC32_COMBINE => r(
                crc32_combine(a[0] as u32, a[1] as u32, a[2]) as i64,
                vec![],
                vec![],
                String::new(),
            ),
            ADLER32_COMBINE => r(
                adler32_combine(a[0] as u32, a[1] as u32, a[2]) as i64,
                vec![],
                vec![],
                String::new(),
            ),
            CRC32_COMBINE_GEN => r(
                crc32_combine_gen(a[0]) as i64,
                vec![],
                vec![],
                String::new(),
            ),
            CRC32_COMBINE_OP => r(
                crc32_combine_op(a[0] as u32, a[1] as u32, a[2] as u32) as i64,
                vec![],
                vec![],
                String::new(),
            ),
            CRC32_Z => r(
                crc32_z(a[0] as u32, Some(blob)) as i64,
                vec![],
                vec![],
                String::new(),
            ),
            ADLER32_Z => r(
                adler32_z(a[0] as u32, Some(blob)) as i64,
                vec![],
                vec![],
                String::new(),
            ),
            COMPRESS2 => {
                let mut dest = vec![0u8; a[1] as usize];
                let (ret, n) = compress2(&mut dest, blob, a[0] as i32);
                dest.truncate(n);
                r(ret as i64, vec![n as i64], dest, String::new())
            }
            UNCOMPRESS2 => {
                let (ret, v, consumed) = uncompress2(blob, a[0] as usize);
                r(
                    ret as i64,
                    vec![v.len() as i64, consumed as i64],
                    v,
                    String::new(),
                )
            }
            COMPRESSBOUND => r(
                0,
                vec![compress_bound(a[0] as u64) as i64],
                vec![],
                String::new(),
            ),
            INFBACK => {
                let mut ib = match InflateBack::new(a[0] as i32) {
                    Ok(b) => b,
                    Err(e) => return r(e as i64, vec![], vec![], String::new()),
                };
                let chunk = a[1] as usize;
                let mut pos = 0usize;
                let mut outv: Vec<u8> = Vec::new();
                let res = ib.inflate_back(
                    &[],
                    |slot: &mut &[u8]| {
                        let mut n = blob.len() - pos;
                        if n == 0 {
                            return 0;
                        }
                        if chunk != 0 && n > chunk {
                            n = chunk;
                        }
                        *slot = &blob[pos..pos + n];
                        pos += n;
                        n as u32
                    },
                    |w: &[u8]| {
                        outv.extend_from_slice(w);
                        0
                    },
                );
                r(
                    res.ret as i64,
                    vec![res.avail_in as i64, res.in_failed as i64],
                    outv,
                    ib.msg().unwrap_or_default(),
                )
            }
            FLAGS => r(
                0,
                vec![zlib_compile_flags() as i64],
                vec![],
                zlib_version().to_string(),
            ),
            ZERROR => r(0, vec![], vec![], z_error(a[0] as i32).to_string()),
            c if (GZOPEN..=GZFWRITE).contains(&c) => run_gz(c, &mut self.gzs[slot], a, blob),
            c => panic!("bad op {}", c),
        }
    }
}

fn run_gz(code: u8, slot: &mut Option<GzFile>, a: [i64; 6], blob: &[u8]) -> Resp {
    let fin = |slot: &Option<GzFile>, ret: i64, data: Vec<u8>| {
        let (m, en) = match slot.as_ref() {
            Some(f) => {
                let (m, en) = f.error();
                (m.to_string(), en)
            }
            None => (String::new(), 0),
        };
        Resp {
            ret,
            extra: vec![en as i64],
            data,
            msg: m,
        }
    };
    let plain = |ret: i64| Resp {
        ret,
        extra: vec![0],
        data: vec![],
        msg: String::new(),
    };
    match code {
        GZOPEN => {
            let z = blob.iter().position(|&c| c == 0).unwrap();
            let path = std::str::from_utf8(&blob[..z]).unwrap();
            let mode = std::str::from_utf8(&blob[z + 1..blob.len() - 1]).unwrap();
            *slot = GzFile::open(path, mode);
            Resp {
                ret: slot.is_some() as i64,
                extra: vec![],
                data: vec![],
                msg: String::new(),
            }
        }
        GZWRITE => {
            let r = slot.as_mut().unwrap().write(blob) as i64;
            fin(slot, r, vec![])
        }
        GZREAD => {
            let mut buf = vec![0u8; a[0] as usize];
            let n = slot.as_mut().unwrap().read(&mut buf);
            buf.truncate(if n > 0 { n as usize } else { 0 });
            fin(slot, n as i64, buf)
        }
        GZPUTC => {
            let r = slot.as_mut().unwrap().putc(a[0] as i32) as i64;
            fin(slot, r, vec![])
        }
        GZPUTS => {
            let r = slot.as_mut().unwrap().puts(blob) as i64;
            fin(slot, r, vec![])
        }
        GZPRINTF => {
            let r = slot
                .as_mut()
                .unwrap()
                .printf(std::str::from_utf8(blob).unwrap()) as i64;
            fin(slot, r, vec![])
        }
        GZFLUSH => {
            let r = slot.as_mut().unwrap().flush(a[0] as i32) as i64;
            fin(slot, r, vec![])
        }
        GZSETPARAMS => {
            let r = slot.as_mut().unwrap().setparams(a[0] as i32, a[1] as i32) as i64;
            fin(slot, r, vec![])
        }
        GZSEEK => {
            let r = slot.as_mut().unwrap().seek(a[0], a[1] as i32);
            fin(slot, r, vec![])
        }
        GZTELL => {
            let r = slot.as_ref().unwrap().tell();
            fin(slot, r, vec![])
        }
        GZOFFSET => {
            let r = slot.as_mut().unwrap().offset();
            fin(slot, r, vec![])
        }
        GZEOF => {
            let r = slot.as_ref().unwrap().eof() as i64;
            fin(slot, r, vec![])
        }
        GZDIRECT => {
            let r = slot.as_mut().unwrap().direct() as i64;
            fin(slot, r, vec![])
        }
        GZGETC => {
            let r = slot.as_mut().unwrap().getc() as i64;
            fin(slot, r, vec![])
        }
        GZUNGETC => {
            let r = slot.as_mut().unwrap().ungetc(a[0] as i32) as i64;
            fin(slot, r, vec![])
        }
        GZGETS => {
            let mut buf = vec![0u8; a[0].max(1) as usize];
            let buf_len = a[0].max(0) as usize;
            let res = slot.as_mut().unwrap().gets(&mut buf[..buf_len]);
            let n = buf.iter().position(|&c| c == 0).unwrap_or(buf.len());
            buf.truncate(if res.is_some() { n } else { 0 });
            fin(slot, res.is_some() as i64, buf)
        }
        GZREWIND => {
            let r = slot.as_mut().unwrap().rewind() as i64;
            fin(slot, r, vec![])
        }
        GZBUFFER => {
            let r = slot.as_mut().unwrap().buffer(a[0] as u32) as i64;
            fin(slot, r, vec![])
        }
        GZCLOSE => {
            let r = slot.as_mut().unwrap().close() as i64;
            *slot = None;
            plain(r)
        }
        GZCLOSE_R => plain(slot.as_mut().unwrap().close_r() as i64),
        GZCLOSE_W => plain(slot.as_mut().unwrap().close_w() as i64),
        GZCLEARERR => {
            slot.as_mut().unwrap().clearerr();
            fin(slot, 0, vec![])
        }
        GZFREAD => {
            let mut buf = vec![0u8; (a[0] * a[1]) as usize];
            let n = slot
                .as_mut()
                .unwrap()
                .fread(&mut buf, a[0] as usize, a[1] as usize);
            buf.truncate(n * a[0] as usize);
            fin(slot, n as i64, buf)
        }
        GZFWRITE => {
            let n = slot
                .as_mut()
                .unwrap()
                .fwrite(blob, a[0] as usize, a[1] as usize) as i64;
            fin(slot, n, vec![])
        }
        _ => unreachable!(),
    }
}

/// Runs `ops` against the C oracle and rs-zlib and panics at the first differing response.
pub fn assert_same(label: &str, ops: &[Op]) {
    let c = run_c(ops);
    let rs = run_rs(ops);
    compare(label, ops, &c, &rs);
}

pub fn compare(label: &str, ops: &[Op], c: &[Resp], rs: &[Resp]) {
    for (i, ((op, x), y)) in ops.iter().zip(c).zip(rs).enumerate() {
        if x != y {
            let dd = x.data.iter().zip(&y.data).position(|(p, q)| p != q);
            let trace: Vec<String> = ops[..=i]
                .iter()
                .zip(c)
                .map(|(o, r)| {
                    format!(
                        "  code {} slot {} a {:?} blob {}B -> ret {} extra {:?}",
                        o.code,
                        o.slot,
                        &o.a[..4],
                        o.blob.len(),
                        r.ret,
                        r.extra
                    )
                })
                .collect();
            if std::env::var_os("ZDIFF_TRACE").is_some() {
                eprintln!("{}", trace.join("\n"));
            }
            if let Some(k) = dd {
                let lo = k.saturating_sub(12);
                eprintln!(
                    "C  data[{lo}..]: {:02x?}",
                    &x.data[lo..(k + 12).min(x.data.len())]
                );
                eprintln!(
                    "RS data[{lo}..]: {:02x?}",
                    &y.data[lo..(k + 12).min(y.data.len())]
                );
                if std::env::var_os("ZDIFF_TRACE").is_some() {
                    eprintln!("blob: {:02x?}", op.blob);
                }
            }
            panic!(
                "{}: op #{} (code {}, slot {}, a {:?}, blob {} bytes) differs\n  C : ret {} extra {:?} msg {:?} data {} bytes\n  RS: ret {} extra {:?} msg {:?} data {} bytes\n  first differing data byte: {:?}",
                label, i, op.code, op.slot, op.a, op.blob.len(),
                x.ret, x.extra, x.msg, x.data.len(),
                y.ret, y.extra, y.msg, y.data.len(), dd
            );
        }
    }
}

// ---- deterministic data generators (xorshift)

pub struct Rng(pub u64);
impl Rng {
    pub fn next(&mut self) -> u64 {
        let mut x = self.0;
        x ^= x << 13;
        x ^= x >> 7;
        x ^= x << 17;
        self.0 = x;
        x
    }
    pub fn below(&mut self, n: u64) -> u64 {
        self.next() % n
    }
}

/// Varied test inputs: (name, bytes).
pub fn corpus() -> Vec<(&'static str, Vec<u8>)> {
    let mut rng = Rng(0x9e3779b97f4a7c15);
    let mut v: Vec<(&'static str, Vec<u8>)> = Vec::new();
    v.push(("empty", vec![]));
    v.push(("one", vec![42]));
    v.push(("zeros64k", vec![0u8; 70000]));
    let text =
        "The quick brown fox jumps over the lazy dog. Pack my box with five dozen liquor jugs. "
            .repeat(900);
    v.push(("text", text.into_bytes()));
    let rnd: Vec<u8> = (0..40000).map(|_| rng.next() as u8).collect();
    v.push(("random", rnd));
    // semi-compressible: random words from a small dictionary
    let words = [
        "alpha", "beta", "gamma", "delta", "epsilon", "zeta", "eta", "theta", "iota", "kappa",
    ];
    let mut s = String::new();
    for _ in 0..12000 {
        s.push_str(words[rng.below(10) as usize]);
        s.push(if rng.below(7) == 0 { '\n' } else { ' ' });
    }
    v.push(("words", s.into_bytes()));
    // runs
    let mut runs = Vec::new();
    for _ in 0..800 {
        let b = rng.next() as u8;
        let n = 1 + rng.below(300) as usize;
        runs.extend(std::iter::repeat_n(b, n));
    }
    v.push(("runs", runs));
    // binary-ish with long-distance repeats
    let mut blk: Vec<u8> = (0..5000).map(|_| rng.next() as u8).collect();
    let mut rep = Vec::new();
    for i in 0..30 {
        rep.extend_from_slice(&blk);
        blk[(i * 37) % 5000] ^= 0x55;
    }
    v.push(("longrep", rep));
    // image-like rows (png filter style): gradients
    let mut img = Vec::new();
    for y in 0..200u32 {
        for x in 0..300u32 {
            img.push(((x * 3 + y * 5) & 0xff) as u8);
        }
    }
    v.push(("gradient", img));
    v
}

// ---- planning adaptive op sequences: the Rust machine runs alongside and tells how much each call consumed, the
// finished script is then replayed against the C driver and compared response by response.

pub struct Planner {
    pub ops: Vec<Op>,
    pub m: RsMachine,
}

impl Default for Planner {
    fn default() -> Self {
        Self::new()
    }
}

impl Planner {
    pub fn new() -> Planner {
        Planner {
            ops: Vec::new(),
            m: RsMachine::new(),
        }
    }
    /// Appends `op` and returns the Rust response to it.
    pub fn push(&mut self, op: Op) -> Resp {
        let r = self.m.step(&op);
        self.ops.push(op);
        r
    }
    pub fn mark(&self) -> usize {
        self.ops.len()
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum FlushMix {
    /// Z_NO_FLUSH, then Z_FINISH
    Plain,
    /// random flush modes (no flush, sync, full, partial, block)
    Mixed,
}

fn pick<T: Copy>(rng: &mut Rng, v: &[T]) -> T {
    v[rng.below(v.len() as u64) as usize]
}

/// Plans a whole deflate of `data` on the initialised deflate slot `slot`: random chunking, output buffer sizes and
/// flush modes, ending with Z_FINISH when `finish`.
pub fn plan_deflate(
    p: &mut Planner,
    slot: u8,
    data: &[u8],
    rng: &mut Rng,
    mix: FlushMix,
    finish: bool,
) {
    let len = data.len();
    let mut pos = 0usize;
    let mut calls = 0usize;
    let caps_floor = (len / 150).max(16) as i64;
    loop {
        let remaining = len - pos;
        let chunk = if remaining == 0 {
            0
        } else {
            let c = if calls < 6 && rng.below(3) == 0 {
                1 + rng.below(5) as usize
            } else {
                match rng.below(4) {
                    0 => len / 300 + 1,
                    1 => len / 50 + 1,
                    2 => len / 7 + 1,
                    _ => remaining,
                }
            };
            c.min(remaining)
        };
        let last = pos + chunk == len;
        let flush = if last && finish {
            Z_FINISH
        } else if mix == FlushMix::Plain || rng.below(3) != 0 {
            Z_NO_FLUSH
        } else {
            pick(rng, &[Z_SYNC_FLUSH, Z_FULL_FLUSH, Z_PARTIAL_FLUSH, Z_BLOCK])
        };
        let outcap = pick(
            rng,
            &[
                caps_floor,
                caps_floor * 7,
                1000.max(caps_floor),
                70000,
                300000,
            ],
        );
        let r = p.push(Op::new(
            DDEFL,
            slot,
            &[outcap, flush as i64],
            &data[pos..pos + chunk],
        ));
        let (ci, co) = (r.extra[0] as usize, r.extra[1]);
        pos += ci;
        calls += 1;
        if r.ret == Z_STREAM_END as i64 || calls > 4000 {
            break;
        }
        if r.ret < 0 && r.ret != Z_BUF_ERROR as i64 {
            break;
        }
        if pos == len && !finish && (flush == Z_NO_FLUSH || co < outcap) {
            break;
        }
        if r.ret == Z_BUF_ERROR as i64 && ci == 0 && co == 0 && flush == Z_FINISH {
            break;
        }
    }
}

/// Plans inflating `stream` on the initialised inflate slot: random chunking, output sizes and flush modes. A
/// `Z_NEED_DICT` is answered with `dict` when given. Stops at the end of the stream, an error or after 4000 calls.
pub fn plan_inflate(
    p: &mut Planner,
    slot: u8,
    stream: &[u8],
    rng: &mut Rng,
    dict: Option<&[u8]>,
    flushes: &[i32],
) {
    let len = stream.len();
    let mut pos = 0usize;
    let mut calls = 0usize;
    let mut stalls = 0;
    loop {
        let remaining = len - pos;
        let chunk = match rng.below(4) {
            0 => 1 + rng.below(3) as usize,
            1 => len / 40 + 1,
            2 => len / 5 + 1,
            _ => remaining,
        }
        .min(remaining);
        let flush = pick(rng, flushes);
        let outcap = pick(rng, &[1i64, 5, 64, 300, 4096, 100000]);
        let r = p.push(Op::new(
            IINFL,
            slot,
            &[outcap, flush as i64],
            &stream[pos..pos + chunk],
        ));
        let (ci, co) = (r.extra[0] as usize, r.extra[1]);
        pos += ci;
        calls += 1;
        if ci == 0 && co == 0 {
            stalls += 1;
        } else {
            stalls = 0;
        }
        if r.ret == Z_STREAM_END as i64
            || r.ret == Z_DATA_ERROR as i64
            || r.ret == Z_STREAM_ERROR as i64
            || r.ret == Z_MEM_ERROR as i64
        {
            break;
        }
        if r.ret == Z_NEED_DICT as i64 {
            match dict {
                Some(d) => {
                    let sr = p.push(Op::new(ISETDICT, slot, &[], d));
                    if sr.ret != Z_OK as i64 {
                        break;
                    }
                }
                None => break,
            }
        }
        if calls > 4000 || stalls > 6 {
            break;
        }
    }
}

/// Input corpora: the generated ones of `corpus()` plus real files (PngSuite pixel data, pngtest.png, sources and
/// documents of the zlib checkout). Names are for failure messages.
pub fn big_corpus() -> Vec<(String, Vec<u8>)> {
    let mut v: Vec<(String, Vec<u8>)> = corpus()
        .into_iter()
        .map(|(n, d)| (n.to_string(), d))
        .collect();
    let o = oracle_dir_pub();
    for f in [
        "deflate.c",
        "zlib.h",
        "ChangeLog",
        "inflate.c",
        "trees.c",
        "crc32.c",
    ] {
        if let Ok(d) = std::fs::read(o.join(f)) {
            v.push((format!("zlib/{f}"), d));
        }
    }
    let lp = o.parent().map(|p| p.join("libpng"));
    if let Some(lp) = lp {
        if let Ok(d) = std::fs::read(lp.join("pngtest.png")) {
            v.push(("pngtest.png".into(), d));
        }
        let mut names: Vec<_> = std::fs::read_dir(lp.join("contrib/pngsuite"))
            .map(|rd| {
                rd.filter_map(|e| e.ok())
                    .map(|e| e.path())
                    .filter(|p| p.extension().is_some_and(|x| x == "png"))
                    .collect()
            })
            .unwrap_or_default();
        names.sort();
        for p in names {
            if let Ok(d) = std::fs::read(&p) {
                if let Some(z) = png_idat(&d) {
                    let name = p.file_name().unwrap().to_string_lossy().into_owned();
                    let (r, raw, _) = uncompress2(&z, 1 << 24);
                    if r == Z_OK {
                        v.push((format!("pngsuite/{name} (pixels)"), raw));
                    }
                }
            }
        }
    }
    v
}

/// The concatenated IDAT payload of a PNG file (a zlib stream), if the file parses.
pub fn png_idat(png: &[u8]) -> Option<Vec<u8>> {
    if png.len() < 8 || &png[..8] != b"\x89PNG\r\n\x1a\n" {
        return None;
    }
    let mut pos = 8;
    let mut out = Vec::new();
    while pos + 8 <= png.len() {
        let n = u32::from_be_bytes(png[pos..pos + 4].try_into().ok()?) as usize;
        let ty = &png[pos + 4..pos + 8];
        if pos + 12 + n > png.len() {
            return None;
        }
        if ty == b"IDAT" {
            out.extend_from_slice(&png[pos + 8..pos + 8 + n]);
        }
        pos += 12 + n;
    }
    if out.is_empty() {
        None
    } else {
        Some(out)
    }
}

/// A random slice of a random corpus entry (lengths skewed small, occasionally large).
pub fn random_input<'a>(rng: &mut Rng, corpus: &'a [(String, Vec<u8>)]) -> (&'a str, &'a [u8]) {
    let (n, d) = &corpus[rng.below(corpus.len() as u64) as usize];
    let want = match rng.below(10) {
        0 => 0,
        1 => 1 + rng.below(3) as usize,
        2..=4 => 1 + rng.below(600) as usize,
        5..=7 => 1 + rng.below(12000) as usize,
        8 => 1 + rng.below(40000) as usize,
        _ => d.len(),
    }
    .min(d.len());
    let start = if d.len() > want {
        rng.below((d.len() - want) as u64 + 1) as usize
    } else {
        0
    };
    (n.as_str(), &d[start..start + want])
}
