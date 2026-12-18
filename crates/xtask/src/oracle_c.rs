//! `build-oracle-c`: the original C libpng + zlib built with gcc into `target/oracle-c/<flavour>/` as static libraries
//! plus the include directory the upstream C test programs are compiled against.
//!
//! Flavours: `default` (the prebuilt `pnglibconf.h`) and `full` (every default-off option switched on: the prebuilt
//! header with each `/*#undef PNG_X_SUPPORTED*/` turned into a `#define`); each scalar by default, `-simd` suffix for
//! the architecture's filter/palette SIMD code (NEON on aarch64, SSE2 on x86_64).

use crate::util::*;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Cfg {
    /// Full-feature `pnglibconf.h` (every default-off option on).
    pub full: bool,
    /// Architecture SIMD code enabled.
    pub simd: bool,
}

impl Cfg {
    pub fn name(&self) -> String {
        format!(
            "{}{}",
            if self.full { "full" } else { "default" },
            if self.simd { "-simd" } else { "" }
        )
    }
}

/// A finished C build.
pub struct OracleC {
    /// png.h pngconf.h pnglibconf.h zlib.h zconf.h
    pub include: PathBuf,
    pub libpng: PathBuf,
    pub libz: PathBuf,
}

/// The libpng library sources of the `.c` files in the CMake `libpng_sources` list.
const PNG_SOURCES: &[&str] = &[
    "png.c",
    "pngerror.c",
    "pngget.c",
    "pngmem.c",
    "pngpread.c",
    "pngread.c",
    "pngrio.c",
    "pngrtran.c",
    "pngrutil.c",
    "pngset.c",
    "pngtrans.c",
    "pngwio.c",
    "pngwrite.c",
    "pngwtran.c",
    "pngwutil.c",
];

const ZLIB_SOURCES: &[&str] = &[
    "adler32.c",
    "compress.c",
    "crc32.c",
    "deflate.c",
    "gzclose.c",
    "gzlib.c",
    "gzread.c",
    "gzwrite.c",
    "infback.c",
    "inffast.c",
    "inflate.c",
    "inftrees.c",
    "trees.c",
    "uncompr.c",
    "zutil.c",
];

/// The `pnglibconf.h` text for a configuration.
///
/// `skip_neon_check`: leave `PNG_ARM_NEON_CHECK_SUPPORTED` off (libpng's `arm_init.c` is `#error` when it is defined
/// on ARM64 with the NEON code compiled in).
pub fn pnglibconf(prebuilt: &str, full: bool, skip_neon_check: bool) -> String {
    if !full {
        return prebuilt.to_string();
    }
    let mut out = String::with_capacity(prebuilt.len());
    for line in prebuilt.lines() {
        if let Some(rest) = line.strip_prefix("/*#undef ") {
            if let Some(name) = rest.strip_suffix("*/") {
                if skip_neon_check && name == "PNG_ARM_NEON_CHECK_SUPPORTED" {
                    out.push_str(line);
                    out.push('\n');
                    continue;
                }
                out.push_str("#define ");
                out.push_str(name);
                out.push('\n');
                continue;
            }
        }
        out.push_str(line);
        out.push('\n');
    }
    out
}

fn write_if_changed(p: &Path, text: &str) -> Result<()> {
    if fs::read_to_string(p).ok().as_deref() != Some(text) {
        fs::write(p, text).ctx(format!("write {}", p.display()))?;
    }
    Ok(())
}

/// Architecture-specific extra libpng sources and defines for `-simd` / scalar.
fn arch_flags(simd: bool) -> (Vec<&'static str>, Vec<&'static str>) {
    if cfg!(target_arch = "aarch64") {
        if simd {
            (
                vec![
                    "arm/arm_init.c",
                    "arm/filter_neon_intrinsics.c",
                    "arm/palette_neon_intrinsics.c",
                ],
                vec!["-DPNG_ARM_NEON_OPT=2"],
            )
        } else {
            (vec![], vec!["-DPNG_ARM_NEON_OPT=0"])
        }
    } else if cfg!(target_arch = "x86_64") {
        if simd {
            (
                vec!["intel/intel_init.c", "intel/filter_sse2_intrinsics.c"],
                vec!["-DPNG_INTEL_SSE_OPT=1"],
            )
        } else {
            (vec![], vec!["-DPNG_INTEL_SSE_OPT=0"])
        }
    } else {
        (vec![], vec![])
    }
}

fn compile(cc_args: &[String], src: &Path, obj: &Path, deps: &[&Path]) -> Result<()> {
    let mut inputs: Vec<&Path> = vec![src];
    inputs.extend_from_slice(deps);
    if !stale(obj, &inputs) {
        return Ok(());
    }
    let mut c = Command::new("gcc");
    c.args(cc_args).arg("-c").arg(src).arg("-o").arg(obj);
    let (ok, text) = capture_both(&mut c)?;
    if ok {
        Ok(())
    } else {
        Err(format!("compiling {} failed:\n{text}", src.display()))
    }
}

/// Builds (incrementally) the C originals for `cfg`.
pub fn build(cfg: Cfg, jobs: usize) -> Result<OracleC> {
    let lp = oracle_libpng()?;
    let zl = oracle_zlib()?;
    // Same place the tests look: $CARGO_TARGET_DIR, else <workspace>/target.
    let target = std::env::var_os("CARGO_TARGET_DIR")
        .map_or_else(|| root().join("target"), std::path::PathBuf::from);
    let base = target.join("oracle-c").join(cfg.name());
    let inc = base.join("include");
    let obj = base.join("obj");
    let lib = base.join("lib");
    for d in [&inc, &obj.join("png"), &obj.join("z"), &lib] {
        fs::create_dir_all(d).ctx(format!("mkdir {}", d.display()))?;
    }
    for h in ["png.h", "pngconf.h"] {
        fs::copy(lp.join(h), inc.join(h)).ctx(format!("copy {h}"))?;
    }
    for h in ["zlib.h", "zconf.h"] {
        fs::copy(zl.join(h), inc.join(h)).ctx(format!("copy {h}"))?;
    }
    let prebuilt = fs::read_to_string(lp.join("scripts/pnglibconf.h.prebuilt"))
        .ctx("read pnglibconf.h.prebuilt")?;
    write_if_changed(
        &inc.join("pnglibconf.h"),
        &pnglibconf(
            &prebuilt,
            cfg.full,
            cfg.simd && cfg!(target_arch = "aarch64"),
        ),
    )?;
    let conf = inc.join("pnglibconf.h");

    let (extra_src, extra_def) = arch_flags(cfg.simd);
    let mut png_args: Vec<String> = ["-O2", "-w", "-fPIC", "-std=gnu11", "-ffp-contract=off"]
        .iter()
        .map(|s| s.to_string())
        .collect();
    png_args.push(format!("-I{}", inc.display()));
    png_args.push(format!("-I{}", lp.display()));
    png_args.extend(extra_def.iter().map(|s| s.to_string()));
    let z_args: Vec<String> = [
        "-O2",
        "-w",
        "-fPIC",
        "-DZ_HAVE_UNISTD_H",
        "-D_LARGEFILE64_SOURCE=1",
    ]
    .iter()
    .map(|s| s.to_string())
    .chain([format!("-I{}", zl.display())])
    .collect();

    // (compiler args, source, object, header deps)
    let mut jobs_v: Vec<(Vec<String>, PathBuf, PathBuf, PathBuf)> = Vec::new();
    for s in PNG_SOURCES.iter().chain(extra_src.iter()) {
        let o = obj.join("png").join(format!("{}.o", s.replace('/', "_")));
        jobs_v.push((png_args.clone(), lp.join(s), o, conf.clone()));
    }
    for s in ZLIB_SOURCES {
        let o = obj.join("z").join(format!("{s}.o"));
        jobs_v.push((z_args.clone(), zl.join(s), o, inc.join("zconf.h")));
    }
    let png_h = lp.join("pngpriv.h");
    let results = par_map(jobs_v.clone(), jobs, |(args, src, o, dep)| {
        compile(&args, &src, &o, &[&dep, &png_h])
    });
    for r in results {
        r?;
    }
    for (lib_name, prefix) in [("libpng.a", "png"), ("libz.a", "z")] {
        let objs: Vec<&PathBuf> = jobs_v
            .iter()
            .filter(|j| j.2.parent().is_some_and(|p| p.ends_with(prefix)))
            .map(|j| &j.2)
            .collect();
        let out = lib.join(lib_name);
        let obj_refs: Vec<&Path> = objs.iter().map(|p| p.as_path()).collect();
        if stale(&out, &obj_refs) {
            let _ = fs::remove_file(&out);
            let mut ar = Command::new("ar");
            ar.arg("rcs").arg(&out);
            for o in &objs {
                ar.arg(o);
            }
            run(&mut ar)?;
        }
    }
    Ok(OracleC {
        include: inc,
        libpng: lib.join("libpng.a"),
        libz: lib.join("libz.a"),
    })
}

/// `cargo xtask build-oracle-c [--simd] [--jobs N] [default|full]`
pub fn run_cmd(args: &[String]) -> Result<()> {
    let mut jobs = default_jobs();
    let mut simd = false;
    let mut only: Option<bool> = None;
    let mut it = args.iter();
    while let Some(a) = it.next() {
        match a.as_str() {
            "--simd" => simd = true,
            "--jobs" | "-j" => {
                jobs = it
                    .next()
                    .and_then(|s| s.parse().ok())
                    .ok_or("--jobs needs a number")?;
            }
            "default" => only = Some(false),
            "full" => only = Some(true),
            other => return Err(format!("build-oracle-c: unknown argument {other}")),
        }
    }
    for full in [false, true] {
        if only.is_some_and(|o| o != full) {
            continue;
        }
        for s in if simd { vec![false, true] } else { vec![false] } {
            let cfg = Cfg { full, simd: s };
            let r = build(cfg, jobs)?;
            println!(
                "oracle-c {}: {}  {}  include {}",
                cfg.name(),
                r.libpng.display(),
                r.libz.display(),
                r.include.display()
            );
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn full_config_turns_undefs_into_defines() {
        let pre = "#define PNG_A_SUPPORTED\n/*#undef PNG_B_SUPPORTED*/\n";
        assert_eq!(pnglibconf(pre, false, false), pre);
        assert_eq!(
            pnglibconf(pre, true, false),
            "#define PNG_A_SUPPORTED\n#define PNG_B_SUPPORTED\n"
        );
    }
}
