//! Compiles `simplified_roundtrip.c` with the system C compiler against the original headers
//! (`include/{default,full}`) and runs it against the built cdylib and staticlib of png-capi: the whole simplified API
//! (`png_image_*`) through the real C ABI.
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::OnceLock;

/// Paths of the package's cdylib and staticlib, from `cargo build -p png-capi --message-format=json` (the artifacts of
/// the test's own profile layout are not reliably discoverable from the test binary; building here also guarantees the
/// libraries are current).
fn libs() -> &'static (PathBuf, PathBuf) {
    static LIBS: OnceLock<(PathBuf, PathBuf)> = OnceLock::new();
    LIBS.get_or_init(|| {
        let cargo = std::env::var("CARGO").unwrap_or_else(|_| "cargo".into());
        let mut cmd = Command::new(cargo);
        cmd.args(["build", "-p", "png-capi", "--message-format=json", "-j4"]);
        if !cfg!(debug_assertions) {
            cmd.arg("--release");
        }
        cmd.current_dir(env!("CARGO_MANIFEST_DIR"));
        let out = cmd.output().expect("run cargo build");
        assert!(
            out.status.success(),
            "cargo build -p png-capi failed:\n{}",
            String::from_utf8_lossy(&out.stderr)
        );
        let (mut so, mut a) = (None, None);
        for line in String::from_utf8_lossy(&out.stdout).lines() {
            if !line.contains("\"reason\":\"compiler-artifact\"")
                || !line.contains("\"name\":\"png_capi\"")
            {
                continue;
            }
            let Some(f) = line
                .split("\"filenames\":[")
                .nth(1)
                .and_then(|r| r.split(']').next())
            else {
                continue;
            };
            for p in f.split(',').map(|p| p.trim().trim_matches('"')) {
                if p.ends_with("/libpng_capi.so") {
                    so = Some(PathBuf::from(p));
                } else if p.ends_with("/libpng_capi.a") {
                    a = Some(PathBuf::from(p));
                }
            }
        }
        (so.expect("cdylib artifact"), a.expect("staticlib artifact"))
    })
}

fn run_variant(variant: &str, link_static: bool) {
    let manifest = Path::new(env!("CARGO_MANIFEST_DIR"));
    let (so, a) = libs();
    let tmp = Path::new(env!("CARGO_TARGET_TMPDIR")).join(format!(
        "simplified-{variant}-{}",
        if link_static { "a" } else { "so" }
    ));
    let _ = std::fs::remove_dir_all(&tmp);
    std::fs::create_dir_all(&tmp).unwrap();
    let exe = tmp.join("roundtrip");

    let mut cc = Command::new(std::env::var("CC").unwrap_or_else(|_| "cc".into()));
    cc.arg("-O1")
        .arg("-Wall")
        .arg("-I")
        .arg(manifest.join("include").join(variant))
        .arg(manifest.join("tests/simplified_roundtrip.c"))
        .arg("-o")
        .arg(&exe);
    if link_static {
        assert!(a.exists(), "missing staticlib {}", a.display());
        cc.arg(a).args(["-lm", "-ldl", "-lpthread"]);
    } else {
        assert!(so.exists(), "missing cdylib {}", so.display());
        cc.arg(so)
            .arg(format!("-Wl,-rpath,{}", so.parent().unwrap().display()))
            .arg("-lm");
    }
    let out = cc.output().expect("run cc");
    assert!(
        out.status.success(),
        "cc failed:\n{}{}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );

    let run = Command::new(&exe)
        .arg(&tmp)
        .output()
        .expect("run test program");
    let stderr = String::from_utf8_lossy(&run.stderr);
    assert!(
        run.status.success(),
        "C program failed ({variant}, static={link_static}):\n{}{}",
        String::from_utf8_lossy(&run.stdout),
        stderr
    );
    assert!(String::from_utf8_lossy(&run.stdout).contains("simplified round trip OK"));
}

#[test]
fn simplified_roundtrip_default_header_shared() {
    run_variant("default", false);
}

#[test]
fn simplified_roundtrip_full_header_shared() {
    run_variant("full", false);
}

#[test]
fn simplified_roundtrip_default_header_static() {
    run_variant("default", true);
}

#[test]
fn simplified_roundtrip_full_header_static() {
    run_variant("full", true);
}
