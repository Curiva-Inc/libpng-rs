//! Bounded program runner for the progs-b differential tests: hard wall-clock timeout, capped captured output, no
//! stdin, no files written (pngvalid / tarith only print). Used instead of `cprogs::run` so that a runaway child can
//! neither hang the test nor fill the disk.
#![allow(dead_code)]

use super::cprogs::Run;
use std::collections::BTreeMap;
use std::io::Read;
use std::os::unix::process::{CommandExt, ExitStatusExt};
use std::path::Path;
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

/// Maximum captured bytes per stream; a child that prints more is killed and the test fails.
pub const OUTPUT_CAP: usize = 32 << 20;

fn drain(
    mut r: impl Read + Send + 'static,
    over: Arc<AtomicBool>,
) -> std::thread::JoinHandle<Vec<u8>> {
    std::thread::spawn(move || {
        let mut buf = Vec::new();
        let mut chunk = [0u8; 65536];
        loop {
            match r.read(&mut chunk) {
                Ok(0) | Err(_) => return buf,
                Ok(n) => {
                    if buf.len() + n > OUTPUT_CAP {
                        over.store(true, Ordering::SeqCst);
                        return buf;
                    }
                    buf.extend_from_slice(&chunk[..n]);
                }
            }
        }
    })
}

/// Run `exe` with `args` in `cwd`; the child is killed (and the test panics) after `timeout` or when a stream exceeds
/// [`OUTPUT_CAP`].
pub fn run_bounded(exe: &Path, argv0: &str, args: &[String], cwd: &Path, timeout: Duration) -> Run {
    let mut child = Command::new(exe)
        .arg0(argv0)
        .args(args)
        .current_dir(cwd)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap_or_else(|e| panic!("cannot run {}: {e}", exe.display()));
    let over = Arc::new(AtomicBool::new(false));
    let out = drain(child.stdout.take().unwrap(), over.clone());
    let err = drain(child.stderr.take().unwrap(), over.clone());
    let start = Instant::now();
    let status = loop {
        if let Some(st) = child.try_wait().expect("wait") {
            break st;
        }
        let timed_out = start.elapsed() > timeout;
        if timed_out || over.load(Ordering::SeqCst) {
            let _ = child.kill();
            let _ = child.wait();
            if timed_out {
                panic!(
                    "{} {:?}: timed out after {:?}",
                    exe.display(),
                    args,
                    timeout
                );
            }
            panic!(
                "{} {:?}: output exceeded {} bytes",
                exe.display(),
                args,
                OUTPUT_CAP
            );
        }
        std::thread::sleep(Duration::from_millis(20));
    };
    let stdout = out.join().unwrap();
    let stderr = err.join().unwrap();
    assert!(
        !over.load(Ordering::SeqCst),
        "{}: output exceeded {} bytes",
        exe.display(),
        OUTPUT_CAP
    );
    let code = match status.code() {
        Some(c) => c,
        None => 128 + status.signal().unwrap_or(0),
    };
    Run {
        stdout,
        stderr,
        code,
        files: BTreeMap::new(),
    }
}
