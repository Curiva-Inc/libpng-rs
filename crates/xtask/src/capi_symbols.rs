//! `capi-symbols`: symbol coverage audit of `png-capi`.
//!
//! Every function the original `png.h` declares with `PNG_EXPORT` / `PNG_EXPORTA` must be an exported symbol of the
//! built library, and the library must export nothing else beyond the documented shim symbols (`png_rs_*`).
//!
//! The declared set is obtained from the C preprocessor, so the `pnglibconf.h`-guarded sections are resolved exactly
//! like a C program including the headers would see them: `png.h` is preprocessed once per header variant
//! (`crates/png-capi/include/{default,full}`) with `PNG_EXPORTA` (which `PNG_EXPORT` expands to, and which pngconf.h
//! only defines when the application has not) replaced by a marker that names the function.  The `full` variant
//! enables every optional feature, so the union of the two is every symbol any configuration can declare.  The
//! exported set is `nm -D --defined-only` of the cdylib (or `nm -g --defined-only` of a static library).
//!
//! `cargo xtask capi-symbols [--lib PATH] [--release]`: without `--lib` the cdylib is built with
//! `cargo build -p png-capi` first.  Exit status 1 on any missing or unexpected symbol.

use crate::util::*;
use std::collections::BTreeSet;
use std::path::{Path, PathBuf};
use std::process::Command;

/// Symbols of the C shim (`csrc/png_rs_shim.c`) that are exported on purpose.
const SHIM_PREFIX: &str = "png_rs_";

/// Names the linker adds to every shared object.
const LINKER_SYMBOLS: &[&str] = &[
    "_init",
    "_fini",
    "_edata",
    "_end",
    "__bss_start",
    "__gmon_start__",
];

const START: &str = "PNGRS_SYM";
const END: &str = "PNGRS_END";

/// The `PNG_EXPORT`ed function names of `png.h` as configured by the headers in `include`.
fn declared(include: &Path) -> Result<BTreeSet<String>> {
    let cc = std::env::var("CC").unwrap_or_else(|_| "cc".into());
    let src = std::env::temp_dir().join(format!("capi-symbols-{}.c", std::process::id()));
    std::fs::write(&src, "#include <png.h>\n").ctx("write probe source")?;
    let mut cmd = Command::new(cc);
    cmd.arg("-E")
        .arg("-I")
        .arg(include)
        .arg(format!(
            "-DPNG_EXPORTA(ordinal,type,name,args,attributes)={START} name {END}"
        ))
        .arg("-DPNG_REMOVED(ordinal,type,name,args,attributes)=")
        .arg(&src);
    let text = capture(&mut cmd);
    let _ = std::fs::remove_file(&src);
    let text = text?;
    let mut out = BTreeSet::new();
    let toks: Vec<&str> = text.split_whitespace().collect();
    for (i, t) in toks.iter().enumerate() {
        if *t == START {
            match (toks.get(i + 1), toks.get(i + 2)) {
                (Some(name), Some(e)) if e.trim_end_matches(';') == END => {
                    out.insert((*name).to_string());
                }
                _ => return Err(format!("unexpected PNG_EXPORT expansion near token {i}")),
            }
        }
    }
    if out.is_empty() {
        return Err(format!(
            "no PNG_EXPORT declarations found in {}",
            include.display()
        ));
    }
    Ok(out)
}

/// Every function name `png.h` declares through an export macro in any configuration: a textual scan that ignores the
/// `#ifdef` guards (so `png_err`, declared only when error text is compiled out, and the like are known names).
fn declared_any_config(include: &Path) -> Result<BTreeSet<String>> {
    let text = std::fs::read_to_string(include.join("png.h")).ctx("read png.h")?;
    let mut out = BTreeSet::new();
    for mac in [
        "PNG_EXPORT(",
        "PNG_EXPORTA(",
        "PNG_FP_EXPORT(",
        "PNG_FIXED_EXPORT(",
    ] {
        for (at, _) in text.match_indices(mac) {
            // The macro name must start the token ("PNG_EXPORT(" must not match inside "PNG_FP_EXPORT(").
            if text[..at]
                .chars()
                .next_back()
                .is_some_and(|c| c.is_alphanumeric() || c == '_')
            {
                continue;
            }
            // Third argument: `mac(ordinal, type, name, ...`.
            if let Some(name) = text[at + mac.len()..].split(',').nth(2) {
                let name = name.trim();
                if name.starts_with("png_") && name.chars().all(|c| c.is_alphanumeric() || c == '_')
                {
                    out.insert(name.to_string());
                }
            }
        }
    }
    Ok(out)
}

/// Defined, globally visible symbols of a shared (`nm -D`) or static library.
fn exported(lib: &Path) -> Result<BTreeSet<String>> {
    let is_static = lib.extension().is_some_and(|e| e == "a");
    let mut cmd = Command::new("nm");
    if is_static {
        cmd.args(["-g", "--defined-only"]);
    } else {
        cmd.args(["-D", "--defined-only"]);
    }
    let text = capture(cmd.arg(lib))?;
    let mut out = BTreeSet::new();
    for line in text.lines() {
        // "<addr> <type> <name>" (static libraries also print "member.o:" headers and blank lines)
        let f: Vec<&str> = line.split_whitespace().collect();
        if f.len() == 3 && f[1].len() == 1 {
            // Only code/data symbols count; weak and indirect-function symbols are exports as well.
            if "TDBRWVuiGSdtbrvw".contains(f[1]) {
                // Version suffix of versioned dynamic symbols (`name@@VER`).
                out.insert(f[2].split('@').next().unwrap_or(f[2]).to_string());
            }
        }
    }
    Ok(out)
}

/// Builds the cdylib of png-capi and returns its path (from cargo's JSON artifact messages).
fn build_cdylib(release: bool) -> Result<PathBuf> {
    let mut cmd = Command::new(std::env::var("CARGO").unwrap_or_else(|_| "cargo".into()));
    cmd.env("PATH", path_with_cargo())
        .current_dir(root())
        .args(["build", "-p", "png-capi", "--message-format=json", "-j4"]);
    if release {
        cmd.arg("--release");
    }
    let text = capture(&mut cmd)?;
    let mut found = None;
    for line in text.lines() {
        if !line.contains("\"reason\":\"compiler-artifact\"")
            || !line.contains("\"name\":\"png_capi\"")
        {
            continue;
        }
        let Some(files) = line
            .split("\"filenames\":[")
            .nth(1)
            .and_then(|r| r.split(']').next())
        else {
            continue;
        };
        for p in files.split(',').map(|p| p.trim().trim_matches('"')) {
            if p.ends_with("/libpng_capi.so") {
                found = Some(PathBuf::from(p));
            }
        }
    }
    found.ok_or_else(|| "cargo did not report the png-capi cdylib".to_string())
}

pub fn run_cmd(args: &[String]) -> Result<()> {
    let mut lib: Option<PathBuf> = None;
    let mut release = false;
    let mut it = args.iter();
    while let Some(a) = it.next() {
        match a.as_str() {
            "--lib" => lib = Some(PathBuf::from(it.next().ok_or("--lib needs a path")?)),
            "--release" => release = true,
            other => return Err(format!("capi-symbols: unknown argument {other}")),
        }
    }
    let lib = match lib {
        Some(l) => l,
        None => build_cdylib(release)?,
    };
    let have = exported(&lib)?;
    let inc = root().join("crates/png-capi/include");

    let mut union = BTreeSet::new();
    let mut failed = false;
    for variant in ["default", "full"] {
        let decl = declared(&inc.join(variant))?;
        let missing: Vec<&String> = decl.iter().filter(|s| !have.contains(*s)).collect();
        println!(
            "{variant:<8} png.h declares {:>3} exported functions; missing from {}: {}",
            decl.len(),
            lib.file_name()
                .map(|n| n.to_string_lossy().into_owned())
                .unwrap_or_default(),
            missing.len()
        );
        for m in &missing {
            println!("  MISSING  {m}");
        }
        failed |= !missing.is_empty();
        union.extend(decl);
    }

    // Names png.h declares only in some other configuration (e.g. `png_err` when error text is compiled out): the real
    // library has them in those configurations, so exporting them is allowed (listed as a note).
    let any = declared_any_config(&inc.join("default"))?;
    for o in have
        .iter()
        .filter(|s| !union.contains(*s) && any.contains(*s))
    {
        println!("  note     {o}: declared by png.h only in a configuration neither header variant selects");
    }
    // A static library also carries compiler-builtins/std/libm objects, so only a shared library is checked for extras.
    let is_static = lib.extension().is_some_and(|e| e == "a");
    let extra: Vec<&String> = have
        .iter()
        .filter(|s| {
            !is_static
                && !any.contains(*s)
                && !s.starts_with(SHIM_PREFIX)
                && !LINKER_SYMBOLS.contains(&s.as_str())
        })
        .collect();
    let shim = have.iter().filter(|s| s.starts_with(SHIM_PREFIX)).count();
    println!(
        "union    {} declared; library exports {} symbols ({} shim {SHIM_PREFIX}*, {} unexpected)",
        union.len(),
        have.len(),
        shim,
        extra.len()
    );
    for e in &extra {
        println!("  EXTRA    {e}");
    }
    failed |= !extra.is_empty();

    if failed {
        Err("symbol coverage audit failed".to_string())
    } else {
        println!("OK: every PNG_EXPORT symbol of png.h (both header variants) is exported, nothing else is");
        Ok(())
    }
}
