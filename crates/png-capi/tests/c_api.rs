//! Compiles the C programs in `tests/c/` (roundtrip.c, errors.c) with the system C compiler against the original
//! headers (`include/{default,full}`) and runs them against the built staticlib and cdylib of png-capi: all row APIs,
//! progressive reading, and setjmp/longjmp recovery from library errors and from callbacks that raise errors.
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

fn run_program(program: &str, variant: &str, link_static: bool) {
    let manifest = Path::new(env!("CARGO_MANIFEST_DIR"));
    let (so, a) = libs();
    let tmp = Path::new(env!("CARGO_TARGET_TMPDIR")).join(format!(
        "c-{program}-{variant}-{}",
        if link_static { "a" } else { "so" }
    ));
    let _ = std::fs::remove_dir_all(&tmp);
    std::fs::create_dir_all(&tmp).unwrap();
    let exe = tmp.join(program);

    let mut cc = Command::new(std::env::var("CC").unwrap_or_else(|_| "cc".into()));
    cc.arg("-O1")
        .arg("-g")
        .arg("-Wall")
        .arg("-Wextra")
        .arg("-Wno-clobbered")
        .arg("-Wno-unused-function")
        .arg("-I")
        .arg(manifest.join("include").join(variant))
        .arg(manifest.join("tests/c").join(format!("{program}.c")))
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

    let run = Command::new(&exe).output().expect("run test program");
    assert!(
        run.status.success(),
        "C program {program} failed ({variant}, static={link_static}): {:?}\n{}{}",
        run.status,
        String::from_utf8_lossy(&run.stdout),
        String::from_utf8_lossy(&run.stderr)
    );
    let stdout = String::from_utf8_lossy(&run.stdout);
    assert!(stdout.contains(&format!("{program}: PASS")), "{stdout}");
}

macro_rules! c_test {
    ($name:ident, $prog:literal, $variant:literal, $static:literal) => {
        #[test]
        fn $name() {
            run_program($prog, $variant, $static);
        }
    };
}

c_test!(roundtrip_default_static, "roundtrip", "default", true);
c_test!(roundtrip_default_shared, "roundtrip", "default", false);
c_test!(roundtrip_full_static, "roundtrip", "full", true);
c_test!(errors_default_static, "errors", "default", true);
c_test!(errors_default_shared, "errors", "default", false);
c_test!(errors_full_static, "errors", "full", true);
