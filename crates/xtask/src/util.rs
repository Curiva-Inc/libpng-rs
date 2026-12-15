//! Shared helpers: repository root, locating the shared oracle checkout, running external tools, downloads with
//! checksum verification, a tiny thread pool.

use crate::sha256;
use std::collections::VecDeque;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::Mutex;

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

/// Runs a command with inherited stdio; an error if it cannot be started or exits non-zero.
pub fn run(cmd: &mut Command) -> Result<()> {
    let status = cmd
        .status()
        .map_err(|e| format!("cannot run {cmd:?}: {e}"))?;
    if status.success() {
        Ok(())
    } else {
        Err(format!("{cmd:?} failed: {status}"))
    }
}

/// True if the command ran and exited zero.
pub fn succeeds(cmd: &mut Command) -> bool {
    cmd.status().map(|s| s.success()).unwrap_or(false)
}

/// Captures stdout (stderr stays visible); an error if the command fails.
pub fn capture(cmd: &mut Command) -> Result<String> {
    let out = cmd
        .stderr(Stdio::inherit())
        .output()
        .map_err(|e| format!("cannot run {cmd:?}: {e}"))?;
    if !out.status.success() {
        return Err(format!("{cmd:?} failed: {}", out.status));
    }
    Ok(String::from_utf8_lossy(&out.stdout).into_owned())
}

/// Runs a command capturing stdout and stderr together; returns (success, combined text).
pub fn capture_both(cmd: &mut Command) -> Result<(bool, String)> {
    let out = cmd
        .output()
        .map_err(|e| format!("cannot run {cmd:?}: {e}"))?;
    let mut text = String::from_utf8_lossy(&out.stdout).into_owned();
    text.push_str(&String::from_utf8_lossy(&out.stderr));
    Ok((out.status.success(), text))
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

    #[test]
    fn par_map_keeps_order() {
        let r = par_map((0..50).collect(), 4, |x: u32| x * 2);
        assert_eq!(r, (0..50).map(|x| x * 2).collect::<Vec<_>>());
    }
}
