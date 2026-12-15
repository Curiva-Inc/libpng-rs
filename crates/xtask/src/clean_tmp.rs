//! `clean-tmp`: removes the scratch directories the test suites leave under this checkout's `target/`.

use crate::steps::wants_help;
use crate::util::*;
use std::fs;
use std::path::{Path, PathBuf};

pub const HELP: &str = "remove only scratch/work directories inside this checkout's target/: tmp, tools-c/work, progs-tmp,
progs-c-scratch, tmp-examples, tmp-toolsb, xtask-tmp and progs-c/**/work. Never touches built libraries, binaries,
oracle-c, the cargo build outputs, oracle/ or third_party/. [--dry-run] only list what would go";

/// Scratch directories relative to `target/`.
const SCRATCH: &[&str] = &[
    "tmp",
    "tools-c/work",
    "progs-tmp",
    "progs-c-scratch",
    "tmp-examples",
    "tmp-toolsb",
    "xtask-tmp",
];

/// `target/progs-c/<flavour>/work` style directories: any directory named `work` up to two levels below progs-c.
fn progs_work_dirs(progs_c: &Path) -> Vec<PathBuf> {
    let mut v = Vec::new();
    let Ok(first) = sorted_entries(progs_c) else {
        return v;
    };
    for p in first {
        if p.file_name().is_some_and(|n| n == "work") && is_real_dir(&p) {
            v.push(p.clone());
        }
        if is_real_dir(&p) {
            if let Ok(second) = sorted_entries(&p) {
                v.extend(
                    second
                        .into_iter()
                        .filter(|q| q.file_name().is_some_and(|n| n == "work") && is_real_dir(q)),
                );
            }
        }
    }
    v
}

/// A directory that is not a symlink (symlinks are never followed or removed).
fn is_real_dir(p: &Path) -> bool {
    fs::symlink_metadata(p).is_ok_and(|m| m.is_dir())
}

fn dir_size(p: &Path) -> u64 {
    let mut n = 0;
    if let Ok(rd) = fs::read_dir(p) {
        for e in rd.flatten() {
            if let Ok(m) = fs::symlink_metadata(e.path()) {
                n += if m.is_dir() {
                    dir_size(&e.path())
                } else {
                    m.len()
                };
            }
        }
    }
    n
}

pub fn run_cmd(args: &[String]) -> Result<()> {
    if wants_help(args) {
        println!("clean-tmp: {HELP}");
        return Ok(());
    }
    let mut dry = false;
    for a in args {
        match a.as_str() {
            "--dry-run" | "-n" => dry = true,
            other => return Err(format!("clean-tmp: unknown argument {other} (try --help)")),
        }
    }
    let base = root();
    let target = base.join("target");
    let mut dirs: Vec<PathBuf> = SCRATCH.iter().map(|d| target.join(d)).collect();
    dirs.extend(progs_work_dirs(&target.join("progs-c")));
    let (mut count, mut bytes) = (0, 0u64);
    for d in dirs {
        if !is_real_dir(&d) {
            continue;
        }
        // Belt and braces: never remove anything outside this checkout's target/.
        if !d.starts_with(&target) || d == target {
            return Err(format!("refusing to remove {}", d.display()));
        }
        let size = dir_size(&d);
        println!(
            "{} {} ({} KiB)",
            if dry { "would remove" } else { "removing" },
            rel_to(&base, &d),
            size / 1024
        );
        if !dry {
            fs::remove_dir_all(&d).ctx(format!("remove {}", d.display()))?;
        }
        count += 1;
        bytes += size;
    }
    println!(
        "clean-tmp: {} {count} directories, {} MiB",
        if dry { "would remove" } else { "removed" },
        bytes >> 20
    );
    Ok(())
}
