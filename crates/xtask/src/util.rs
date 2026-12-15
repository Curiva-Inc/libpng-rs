//! Shared helpers: repository root, locating the shared oracle checkout, running external tools, downloads with
//! checksum verification, a tiny thread pool.

use crate::sha256;
use std::collections::{HashMap, VecDeque};
use std::fs;
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{mpsc, Arc, Mutex};
use std::time::{Duration, Instant};

pub type Result<T> = std::result::Result<T, String>;

/// Adds context to an I/O error.
pub trait Ctx<T> {
    fn ctx(self, what: impl std::fmt::Display) -> Result<T>;
}

impl<T> Ctx<T> for std::io::Result<T> {
    fn ctx(self, what: impl std::fmt::Display) -> Result<T> {
        self.map_err(|e| format!("{what}: {e}"))
    }
}

/// The workspace directory of this checkout (a worktree has its own), or `$XTASK_ROOT` when set.
pub fn root() -> PathBuf {
    if let Some(r) = std::env::var_os("XTASK_ROOT") {
        return PathBuf::from(r);
    }
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .and_then(Path::parent)
        .expect("crates/xtask has a grandparent directory")
        .to_path_buf()
}

/// The main checkout: the parent of `git rev-parse --git-common-dir` (that is `root()` itself outside a worktree).
pub fn main_checkout() -> PathBuf {
    let here = root();
    let out = Command::new("git")
        .arg("-C")
        .arg(&here)
        .args(["rev-parse", "--path-format=absolute", "--git-common-dir"])
        .stderr(Stdio::null())
        .output();
    if let Ok(o) = out {
        if o.status.success() {
            let s = String::from_utf8_lossy(&o.stdout).trim().to_string();
            let common = PathBuf::from(s);
            if common.file_name().is_some_and(|n| n == ".git") {
                if let Some(p) = common.parent() {
                    return p.to_path_buf();
                }
            }
        }
    }
    here
}

/// Where the pinned C originals live: `$LIBPNG_RS_ORACLE` if set, else this checkout's `oracle/` if it holds them,
/// else the main checkout's `oracle/` (so every worktree reuses one copy). `fetch-oracle` writes to the same place.
pub fn oracle_dir() -> PathBuf {
    if let Some(p) = std::env::var_os("LIBPNG_RS_ORACLE") {
        return PathBuf::from(p);
    }
    let here = root().join("oracle");
    if here.join("libpng/png.h").is_file() {
        return here;
    }
    let main = main_checkout().join("oracle");
    if main.join("libpng/png.h").is_file() || !here.exists() {
        return main;
    }
    here
}

/// `<oracle>/libpng`, checked to exist.
pub fn oracle_libpng() -> Result<PathBuf> {
    let d = oracle_dir().join("libpng");
    if d.join("png.h").is_file() {
        Ok(d)
    } else {
        Err(format!(
            "{} is missing: run `cargo xtask fetch-oracle` first",
            d.display()
        ))
    }
}

/// `<oracle>/zlib`, checked to exist.
pub fn oracle_zlib() -> Result<PathBuf> {
    let d = oracle_dir().join("zlib");
    if d.join("zlib.h").is_file() {
        Ok(d)
    } else {
        Err(format!(
            "{} is missing: run `cargo xtask fetch-oracle` first",
            d.display()
        ))
    }
}

/// `$HOME/.cargo/bin` prepended to `$PATH`, for child processes that call cargo.
pub fn path_with_cargo() -> std::ffi::OsString {
    let mut dirs: Vec<PathBuf> = Vec::new();
    if let Some(h) = std::env::var_os("HOME") {
        dirs.push(Path::new(&h).join(".cargo/bin"));
    }
    if let Some(p) = std::env::var_os("PATH") {
        dirs.extend(std::env::split_paths(&p));
    }
    std::env::join_paths(dirs).unwrap_or_default()
}

// ---------------------------------------------------------------------------------------------------------------
// Child processes. EVERY child xtask starts goes through `spawn_limited`: it has a wall-clock timeout (the whole
// process tree is killed when it expires) and a cap on the output kept or forwarded. Defaults: 2 h and 256 MiB per
// stream; short helper programs (git, curl, tar, ar, nm, gcc, cmake, ...) get 10 minutes. `$XTASK_TIMEOUT_SECS` and
// `$XTASK_OUTPUT_CAP_MB` override the defaults.
// ---------------------------------------------------------------------------------------------------------------

/// Timeout and output cap of one child process.
#[derive(Clone, Copy, Debug)]
pub struct Limits {
    pub timeout: Duration,
    /// Bytes per stream (stdout, stderr).
    pub cap: usize,
}

fn env_u64(name: &str) -> Option<u64> {
    std::env::var(name).ok().and_then(|s| s.trim().parse().ok())
}

/// `$XTASK_TIMEOUT_SECS` or 7200 s.
pub fn default_timeout() -> Duration {
    Duration::from_secs(env_u64("XTASK_TIMEOUT_SECS").unwrap_or(7200))
}

/// `$XTASK_OUTPUT_CAP_MB` or 256 MiB, in bytes.
pub fn output_cap() -> usize {
    (env_u64("XTASK_OUTPUT_CAP_MB").unwrap_or(256) as usize).saturating_mul(1 << 20)
}

impl Limits {
    pub fn new(timeout: Duration) -> Limits {
        Limits {
            timeout,
            cap: output_cap(),
        }
    }

    /// The limits for `cmd`: short helper programs get 10 minutes (never more than the default), anything else
    /// (cargo, test programs, nested xtask) the default timeout.
    pub fn for_command(cmd: &Command) -> Limits {
        let prog = Path::new(cmd.get_program())
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_default();
        let short = [
            "git", "curl", "tar", "ar", "nm", "kill", "rustc", "cc", "gcc", "cmake", "ctest",
        ];
        let t = default_timeout();
        if short.contains(&prog.as_str()) {
            Limits::new(t.min(Duration::from_secs(600)))
        } else {
            Limits::new(t)
        }
    }
}

/// Where one stream of a child goes.
pub enum Sink {
    /// Forwarded to our own stdout/stderr (up to the cap).
    Tee,
    /// Kept in memory (up to the cap).
    Capture,
    /// Written to a file; the child is killed when the cap is reached.
    File(fs::File),
}

/// The outcome of `spawn_limited`.
#[derive(Debug, Default)]
pub struct Ran {
    pub code: Option<i32>,
    pub success: bool,
    /// Human-readable exit status (`exit status: 1`, `signal: 9`, `timed out after 7200s`, ...).
    pub status: String,
    pub timed_out: bool,
    /// A `Sink::File` stream went over the cap and the child was killed for it.
    pub capped: bool,
    /// A `Capture`/`Tee` stream went over the cap and the rest was discarded.
    pub truncated: bool,
    pub stdout: Vec<u8>,
    pub stderr: Vec<u8>,
}

impl Ran {
    pub fn text(&self) -> String {
        let mut t = String::from_utf8_lossy(&self.stdout).into_owned();
        t.push_str(&String::from_utf8_lossy(&self.stderr));
        t
    }
}

/// Pids of all descendants of `root` (Linux `/proc`; empty elsewhere).
fn descendants(root: u32) -> Vec<u32> {
    let mut kids: HashMap<u32, Vec<u32>> = HashMap::new();
    if let Ok(rd) = fs::read_dir("/proc") {
        for e in rd.flatten() {
            let Some(pid) = e.file_name().to_str().and_then(|n| n.parse::<u32>().ok()) else {
                continue;
            };
            let Ok(stat) = fs::read_to_string(e.path().join("stat")) else {
                continue;
            };
            // "pid (comm) state ppid ...": comm may hold spaces and parentheses, so split after the LAST ')'.
            let Some(rest) = stat.rfind(')').map(|i| &stat[i + 1..]) else {
                continue;
            };
            if let Some(ppid) = rest
                .split_whitespace()
                .nth(1)
                .and_then(|p| p.parse::<u32>().ok())
            {
                kids.entry(ppid).or_default().push(pid);
            }
        }
    }
    let mut out = Vec::new();
    let mut todo = vec![root];
    while let Some(p) = todo.pop() {
        for &k in kids.get(&p).into_iter().flatten() {
            out.push(k);
            todo.push(k);
        }
    }
    out
}

/// Kills a child xtask started and everything below it (so a timed-out `cargo test` does not leave its test binaries
/// running). Only descendants of the child are touched. Does not reap the child.
fn kill_tree(child: &mut Child) {
    for _ in 0..2 {
        let pids = descendants(child.id());
        if !pids.is_empty() {
            // `kill` is a tiny utility that returns at once; it is the one process not run through spawn_limited
            // (it is what spawn_limited uses to enforce its own limit).
            let _ = Command::new("kill")
                .arg("-KILL")
                .args(pids.iter().map(|p| p.to_string()))
                .stdin(Stdio::null())
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .status();
        }
        let _ = child.kill();
    }
}

type Pumped = (Vec<u8>, bool);

/// Reads one stream of the child to its end on a thread; the thread sends `(kept bytes, went over the cap)`.
fn pump<R: Read + Send + 'static>(
    mut src: R,
    mut sink: Sink,
    is_err: bool,
    cap: usize,
    kill_on_cap: Arc<AtomicBool>,
) -> mpsc::Receiver<Pumped> {
    let (tx, rx) = mpsc::channel();
    std::thread::spawn(move || {
        let mut buf = vec![0u8; 64 * 1024];
        let mut kept = Vec::new();
        let mut total = 0usize;
        let mut over = false;
        loop {
            let n = match src.read(&mut buf) {
                Ok(0) => break,
                Ok(n) => n,
                Err(e) if e.kind() == std::io::ErrorKind::Interrupted => continue,
                Err(_) => break,
            };
            let take = n.min(cap.saturating_sub(total));
            total += n;
            let chunk = &buf[..take];
            match &mut sink {
                Sink::Tee => {
                    if take > 0 {
                        // Errors (a closed pipe on our side) must not stop the draining of the child.
                        if is_err {
                            let mut o = std::io::stderr().lock();
                            let _ = o.write_all(chunk);
                            let _ = o.flush();
                        } else {
                            let mut o = std::io::stdout().lock();
                            let _ = o.write_all(chunk);
                            let _ = o.flush();
                        }
                    }
                }
                Sink::Capture => kept.extend_from_slice(chunk),
                Sink::File(f) => {
                    let _ = f.write_all(chunk);
                    if take < n {
                        kill_on_cap.store(true, Ordering::SeqCst);
                    }
                }
            }
            if take < n && !over {
                over = true;
                if matches!(sink, Sink::Tee) {
                    eprintln!(
                        "[xtask: child output cap of {} MiB reached; the rest is discarded]",
                        cap >> 20
                    );
                }
            }
        }
        let _ = tx.send((kept, over));
    });
    rx
}

/// Spawns `cmd` (stdin as configured by the caller) with its stdout and stderr routed to the given sinks, waits for
/// it within `lim.timeout`, and kills the whole process tree when that expires (or when a `Sink::File` stream goes
/// over the cap). Never hangs on pipes held open by stray grandchildren: readers get a short grace period.
pub fn spawn_limited(cmd: &mut Command, out: Sink, err: Sink, lim: Limits) -> Result<Ran> {
    cmd.stdout(Stdio::piped()).stderr(Stdio::piped());
    let mut child = cmd
        .spawn()
        .map_err(|e| format!("cannot run `{}`: {e}", cmd_text(cmd)))?;
    let kill_on_cap = Arc::new(AtomicBool::new(false));
    let rx_out = pump(
        child.stdout.take().expect("piped stdout"),
        out,
        false,
        lim.cap,
        kill_on_cap.clone(),
    );
    let rx_err = pump(
        child.stderr.take().expect("piped stderr"),
        err,
        true,
        lim.cap,
        kill_on_cap.clone(),
    );
    let start = Instant::now();
    let mut timed_out = false;
    let mut capped = false;
    let status = loop {
        match child.try_wait() {
            Ok(Some(st)) => break Ok(st),
            Ok(None) => {}
            Err(e) => break Err(e),
        }
        if kill_on_cap.load(Ordering::SeqCst) {
            capped = true;
            kill_tree(&mut child);
            break child.wait();
        }
        if start.elapsed() > lim.timeout {
            timed_out = true;
            kill_tree(&mut child);
            break child.wait();
        }
        std::thread::sleep(Duration::from_millis(5));
    };
    let status = status.map_err(|e| {
        kill_tree(&mut child);
        format!("cannot wait for `{}`: {e}", cmd_text(cmd))
    })?;
    let grace = Duration::from_secs(10);
    let (stdout, over_o) = rx_out.recv_timeout(grace).unwrap_or_default();
    let (stderr, over_e) = rx_err.recv_timeout(grace).unwrap_or_default();
    Ok(Ran {
        code: status.code(),
        success: status.success() && !timed_out && !capped,
        status: if timed_out {
            format!("timed out after {}s", lim.timeout.as_secs())
        } else if capped {
            format!("output cap of {} MiB exceeded", lim.cap >> 20)
        } else {
            status.to_string()
        },
        timed_out,
        capped,
        truncated: over_o || over_e,
        stdout,
        stderr,
    })
}

/// `program arg arg ...` for messages (no environment or cwd noise).
fn cmd_text(cmd: &Command) -> String {
    let mut t = cmd.get_program().to_string_lossy().into_owned();
    for a in cmd.get_args() {
        t.push(' ');
        t.push_str(&a.to_string_lossy());
    }
    t
}

fn failed(cmd: &Command, r: &Ran) -> String {
    format!("`{}` failed: {}", cmd_text(cmd), r.status)
}

/// Runs a command with stdout/stderr forwarded to ours (capped, with a timeout); an error if it cannot be started or
/// does not succeed.
pub fn run(cmd: &mut Command) -> Result<()> {
    let r = run_tee(cmd)?;
    if r.success {
        Ok(())
    } else {
        Err(failed(cmd, &r))
    }
}

/// Like `run`, but the outcome is returned instead of turned into an error.
pub fn run_tee(cmd: &mut Command) -> Result<Ran> {
    let lim = Limits::for_command(cmd);
    cmd.stdin(Stdio::null());
    spawn_limited(cmd, Sink::Tee, Sink::Tee, lim)
}

/// True if the command ran and exited zero.
pub fn succeeds(cmd: &mut Command) -> bool {
    run_tee(cmd).map(|r| r.success).unwrap_or(false)
}

/// Captures stdout (stderr is forwarded); an error if the command fails.
pub fn capture(cmd: &mut Command) -> Result<String> {
    let lim = Limits::for_command(cmd);
    cmd.stdin(Stdio::null());
    let r = spawn_limited(cmd, Sink::Capture, Sink::Tee, lim)?;
    if !r.success {
        return Err(failed(cmd, &r));
    }
    Ok(String::from_utf8_lossy(&r.stdout).into_owned())
}

/// Runs a command capturing stdout and stderr together; returns (success, combined text).
pub fn capture_both(cmd: &mut Command) -> Result<(bool, String)> {
    let lim = Limits::for_command(cmd);
    cmd.stdin(Stdio::null());
    let r = spawn_limited(cmd, Sink::Capture, Sink::Capture, lim)?;
    let mut text = r.text();
    if r.timed_out || r.capped || r.truncated {
        text.push_str(&format!(
            "\n[xtask: {}]\n",
            if r.truncated && r.success {
                "output truncated at the cap"
            } else {
                &r.status
            }
        ));
    }
    Ok((r.success, text))
}

/// How a program run by `exec_to_files` ended.
pub struct Exec {
    pub code: Option<i32>,
    pub timed_out: bool,
}

/// Runs `cmd` (cwd, stdin, env set by the caller) with stdout and stderr written to files, under `timeout` and the
/// output cap; the child is killed when either is exceeded.
pub fn exec_to_files(
    cmd: &mut Command,
    out: &Path,
    err: &Path,
    append: bool,
    timeout: Duration,
) -> Result<Exec> {
    let open = |p: &Path| {
        fs::OpenOptions::new()
            .create(true)
            .write(true)
            .append(append)
            .truncate(!append)
            .open(p)
            .ctx(format!("open {}", p.display()))
    };
    let (fo, fe) = (open(out)?, open(err)?);
    let r = spawn_limited(cmd, Sink::File(fo), Sink::File(fe), Limits::new(timeout))?;
    if r.capped {
        let _ = open(err).and_then(|mut f| {
            f.write_all(format!("\n[xtask: {}; killed]\n", r.status).as_bytes())
                .ctx("write cap note")
        });
    }
    Ok(Exec {
        code: r.code,
        timed_out: r.timed_out,
    })
}

/// `git -C <dir>`.
pub fn git(dir: &Path) -> Command {
    let mut c = Command::new("git");
    c.arg("-C").arg(dir);
    c
}

/// `git -C <dir> rev-parse HEAD`.
pub fn rev_parse(dir: &Path) -> Result<String> {
    Ok(capture(git(dir).args(["rev-parse", "HEAD"]))?
        .trim()
        .to_string())
}

/// Downloads `url` to `out` with curl (`-sSLf`, optional `-m <timeout>`).
pub fn curl(url: &str, out: &Path, timeout_secs: Option<u32>) -> Result<()> {
    let mut c = Command::new("curl");
    c.arg("-sSLf");
    if let Some(t) = timeout_secs {
        c.arg("-m").arg(t.to_string());
    }
    c.arg("-o").arg(out).arg(url);
    run(&mut c)
}

/// Checks the SHA-256 of a file against a lower-case hex sum; a mismatch is an error.
pub fn verify_sha256(path: &Path, expected: &str) -> Result<()> {
    let got = sha256::hex_of_file(path).ctx(format!("read {}", path.display()))?;
    if got.eq_ignore_ascii_case(expected) {
        Ok(())
    } else {
        Err(format!(
            "SHA-256 mismatch for {}: expected {expected}, got {got}",
            path.display()
        ))
    }
}

/// Directory entries, sorted bytewise by name (the order of a `LC_ALL=C` shell glob / CMake `list(SORT)`).
pub fn sorted_entries(dir: &Path) -> Result<Vec<PathBuf>> {
    let mut v: Vec<PathBuf> = fs::read_dir(dir)
        .ctx(format!("read {}", dir.display()))?
        .map(|e| e.map(|e| e.path()))
        .collect::<std::io::Result<_>>()
        .ctx(format!("read {}", dir.display()))?;
    v.sort_by(|a, b| {
        a.as_os_str()
            .as_encoded_bytes()
            .cmp(b.as_os_str().as_encoded_bytes())
    });
    Ok(v)
}

/// `dir/*.ext` as files, sorted bytewise.
pub fn glob_ext(dir: &Path, ext: &str) -> Result<Vec<PathBuf>> {
    Ok(sorted_entries(dir)?
        .into_iter()
        .filter(|p| {
            p.is_file()
                && p.extension().is_some_and(|e| e == ext)
                && !p
                    .file_name()
                    .is_some_and(|n| n.to_string_lossy().starts_with('.'))
        })
        .collect())
}

/// The modification time of a file, if it exists.
pub fn mtime(p: &Path) -> Option<std::time::SystemTime> {
    fs::metadata(p).and_then(|m| m.modified()).ok()
}

/// True when `out` is missing or older than any of `inputs`.
pub fn stale(out: &Path, inputs: &[&Path]) -> bool {
    let Some(t) = mtime(out) else { return true };
    inputs.iter().any(|i| mtime(i).is_none_or(|m| m > t))
}

/// Runs `f` on every item with at most `jobs` threads; results are returned in input order.
pub fn par_map<T: Send, R: Send>(items: Vec<T>, jobs: usize, f: impl Fn(T) -> R + Sync) -> Vec<R> {
    let n = items.len();
    let queue: Mutex<VecDeque<(usize, T)>> = Mutex::new(items.into_iter().enumerate().collect());
    let results: Mutex<Vec<Option<R>>> = Mutex::new((0..n).map(|_| None).collect());
    std::thread::scope(|s| {
        for _ in 0..jobs.max(1).min(n.max(1)) {
            s.spawn(|| loop {
                let job = queue.lock().expect("queue lock").pop_front();
                let Some((i, item)) = job else { break };
                let r = f(item);
                results.lock().expect("results lock")[i] = Some(r);
            });
        }
    });
    results
        .into_inner()
        .expect("results lock")
        .into_iter()
        .map(|r| r.expect("every job produced a result"))
        .collect()
}

/// Default job count: `$XTASK_JOBS` or 4.
pub fn default_jobs() -> usize {
    std::env::var("XTASK_JOBS")
        .ok()
        .and_then(|s| s.parse().ok())
        .unwrap_or(4)
}

/// `a` as a displayable path relative to `base` when it is below it, else absolute.
pub fn rel_to(base: &Path, a: &Path) -> String {
    a.strip_prefix(base)
        .map(|p| p.display().to_string())
        .unwrap_or_else(|_| a.display().to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn verify_sha256_checks_the_sum() {
        let dir = std::env::temp_dir().join(format!("xtask-test-sha-{}", std::process::id()));
        fs::create_dir_all(&dir).unwrap();
        let f = dir.join("f.txt");
        fs::write(&f, b"abc").unwrap();
        let good = "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad";
        assert!(verify_sha256(&f, good).is_ok());
        let bad = format!("{}0", &good[..63]);
        assert!(verify_sha256(&f, &bad).unwrap_err().contains("mismatch"));
        fs::remove_dir_all(&dir).unwrap();
    }

    fn lim(secs: u64, cap: usize) -> Limits {
        Limits {
            timeout: Duration::from_secs(secs),
            cap,
        }
    }

    #[test]
    fn timeout_kills_the_whole_tree() {
        // `sh` starts a grandchild sleeper; both must die when the timeout expires (this finishes in ~1 s, not 60 s).
        let mut c = Command::new("sh");
        c.args(["-c", "sleep 60 & sleep 60; wait"])
            .stdin(Stdio::null());
        let t = Instant::now();
        let r = spawn_limited(&mut c, Sink::Capture, Sink::Capture, lim(1, 1 << 20)).unwrap();
        assert!(r.timed_out && !r.success, "{r:?}");
        assert!(t.elapsed() < Duration::from_secs(20));
    }

    #[test]
    fn capture_is_capped_and_file_sink_kills() {
        let mut c = Command::new("yes");
        c.stdin(Stdio::null());
        let r = spawn_limited(&mut c, Sink::Capture, Sink::Capture, lim(1, 4096)).unwrap();
        // `yes` never ends on its own: the 1 s timeout stops it; only 4096 bytes were kept.
        assert!(r.timed_out);
        assert_eq!(r.stdout.len(), 4096);
        assert!(r.truncated);

        let path = std::env::temp_dir().join(format!("xtask-test-cap-{}", std::process::id()));
        let f = fs::File::create(&path).unwrap();
        let mut c = Command::new("yes");
        c.stdin(Stdio::null());
        let r = spawn_limited(&mut c, Sink::File(f), Sink::Capture, lim(60, 1 << 16)).unwrap();
        assert!(r.capped && !r.timed_out && !r.success, "{r:?}");
        assert_eq!(fs::metadata(&path).unwrap().len(), 1 << 16);
        fs::remove_file(&path).unwrap();
    }

    #[test]
    fn capture_both_returns_both_streams() {
        let (ok, text) =
            capture_both(Command::new("sh").args(["-c", "echo out; echo err >&2"])).unwrap();
        assert!(ok);
        assert!(text.contains("out") && text.contains("err"));
        assert!(run(Command::new("sh").args(["-c", "exit 3"])).is_err());
    }

    #[test]
    fn par_map_keeps_order() {
        let r = par_map((0..50).collect(), 4, |x: u32| x * 2);
        assert_eq!(r, (0..50).map(|x| x * 2).collect::<Vec<_>>());
    }
}
