//! Headless drivers for the gregbook decoder libraries (the X11 / Win32 front ends `rpng-x`, `rpng2-x`, `rpng-win`,
//! `rpng2-win` are windowing programs and are NOT ported; this module runs the library calls those front ends make
//! and prints a transcript that the differential tests compare against the C libraries).
// C: contrib/gregbook/rpng-x.c, rpng2-x.c (decoding side only)

use super::readpng::ReadPng;
use super::readpng2::*;
use super::readppm::ReadPpm;
use crate::cfile::CIn;
use crate::cutil::{self, args_bytes, path_of, stdout_str, stdout_write};
use std::cell::RefCell;
use std::fs::File;
use std::io::{BufReader, Read};
use std::rc::Rc;

/// `driver_a`: `readpng <display_exponent> <file>` / `readppm <display_exponent> <file>`.
pub fn run_basic(ppm: bool, args: &[Vec<u8>]) -> i32 {
    if args.len() < 3 {
        return 99;
    }
    let exponent = crate::cfile::atof(&args[1]);
    let f = match File::open(path_of(&args[2])) {
        Ok(f) => f,
        Err(_) => {
            stdout_str("cannot open\n");
            return 98;
        }
    };
    if ppm {
        super::readppm::readpng_version_info();
        let mut rp = ReadPpm::new();
        rp.progname = "readppm".into();
        let (rc, w, h) = rp.init(CIn::from_file(f));
        stdout_str(&format!(
            "init rc={rc} w={} h={}\n",
            if rc != 0 { 0 } else { w },
            if rc != 0 { 0 } else { h }
        ));
        if rc != 0 {
            return rc;
        }
        match rp.get_bgcolor() {
            Ok((r, g, b)) => {
                stdout_str(&format!("bgcolor rc=0 r={r} g={g} b={b}\n"));
            }
            Err(rc) => {
                stdout_str(&format!("bgcolor rc={rc}\n"));
            }
        }
        match rp.get_image(exponent) {
            None => {
                stdout_str("image NULL\n");
            }
            Some((img, channels, rowbytes)) => {
                stdout_str(&format!("image channels={channels} rowbytes={rowbytes}\n"));
                stdout_write(&img[..(rowbytes * h).min(img.len() as u64) as usize]);
            }
        }
        rp.cleanup(true);
    } else {
        super::readpng::readpng_version_info();
        let mut rp = ReadPng::new();
        let (rc, w, h) = rp.init(Box::new(BufReader::new(f)));
        stdout_str(&format!("init rc={rc} w={w} h={h}\n"));
        if rc != 0 {
            return rc;
        }
        match rp.get_bgcolor() {
            Ok((r, g, b)) => {
                stdout_str(&format!("bgcolor rc=0 r={r} g={g} b={b}\n"));
            }
            Err(rc) => {
                stdout_str(&format!("bgcolor rc={rc}\n"));
            }
        }
        match rp.get_image(exponent) {
            None => {
                stdout_str("image NULL\n");
            }
            Some(img) => {
                stdout_str(&format!(
                    "image channels={} rowbytes={}\n",
                    img.channels, img.rowbytes
                ));
                stdout_write(&img.pixels);
            }
        }
        rp.cleanup(true);
    }
    0
}

struct Cb {
    done: Rc<RefCell<bool>>,
}

impl MainProgCallbacks for Cb {
    fn init(&mut self, m: &mut MainProg) {
        m.image_data = vec![
            0u8;
            (m.rowbytes.max(0) as usize)
                .saturating_mul(m.height as usize)
                .saturating_add(1)
        ];
        stdout_str(&format!(
            "init w={} h={} rowbytes={} channels={} passes={} bg={},{},{}\n",
            m.width, m.height, m.rowbytes, m.channels, m.passes, m.bg_red, m.bg_green, m.bg_blue
        ));
    }
    fn display_row(&mut self, m: &mut MainProg, row_num: u64) {
        stdout_str(&format!("row {} pass {}\n", row_num, m.pass));
    }
    fn finish_display(&mut self, _m: &mut MainProg) {
        stdout_str("finish\n");
        *self.done.borrow_mut() = true;
    }
}

/// `driver_b`: `readpng2 <chunk_size> <file>`: feeds the file to the progressive reader in chunks.
pub fn run_progressive(args: &[Vec<u8>], intended: bool) -> i32 {
    if args.len() < 3 {
        return 99;
    }
    let mut chunk = String::from_utf8_lossy(&args[1])
        .trim()
        .parse::<usize>()
        .unwrap_or(0);
    if chunk == 0 {
        chunk = 1;
    }
    let mut f = match File::open(path_of(&args[2])) {
        Ok(f) => f,
        Err(_) => return 98,
    };
    readpng2_version_info();
    let done = Rc::new(RefCell::new(false));
    let main = Rc::new(RefCell::new(MainProg {
        display_exponent: 2.2,
        need_bgcolor: true,
        ..Default::default()
    }));
    let cb: Rc<RefCell<dyn MainProgCallbacks>> = Rc::new(RefCell::new(Cb { done: done.clone() }));
    let (mut rp, rc) = if intended {
        Readpng2::init_intended(main.clone(), cb)
    } else {
        Readpng2::init(main.clone(), cb)
    };
    stdout_str(&format!("init rc={rc}\n"));
    if rc != 0 {
        return rc;
    }
    let mut buf = vec![0u8; chunk];
    let mut first = true;
    loop {
        let mut n = 0;
        while n < chunk {
            match f.read(&mut buf[n..]) {
                Ok(0) | Err(_) => break,
                Ok(k) => n += k,
            }
        }
        if n == 0 {
            break;
        }
        if first {
            first = false;
            if n >= 8 {
                stdout_str(&format!(
                    "sig {}\n",
                    if readpng2_check_sig(&buf[..8]) {
                        "ok"
                    } else {
                        "bad"
                    }
                ));
            }
        }
        let rc = rp.decode_data(&buf[..n]);
        if rc != 0 {
            stdout_str(&format!("decode rc={rc}\n"));
            return rc;
        }
        if *done.borrow() {
            break;
        }
    }
    stdout_str(&format!("done={}\n", *done.borrow() as i32));
    {
        let m = main.borrow();
        if !m.image_data.is_empty() {
            let n = (m.rowbytes.max(0) as usize)
                .saturating_mul(m.height as usize)
                .min(m.image_data.len());
            stdout_write(&m.image_data[..n]);
        }
    }
    rp.cleanup();
    0
}

/// Entry of the `gregbook_headless` binary: `gregbook_headless <readpng|readppm|readpng2> <arg> <file>`.
pub fn run() -> ! {
    let args = args_bytes();
    let mode = args.get(1).cloned().unwrap_or_default();
    let rest: Vec<Vec<u8>> = std::iter::once(args[0].clone())
        .chain(args.iter().skip(2).cloned())
        .collect();
    let code = match mode.as_slice() {
        b"readpng" => run_basic(false, &rest),
        b"readppm" => run_basic(true, &rest),
        b"readpng2" => run_progressive(&rest, false),
        b"readpng2-intended" => run_progressive(&rest, true),
        _ => 97,
    };
    cutil::exit(code)
}
