//! The test images: whole PngSuite, `contrib/testpngs` (incl. crashers and badpal), `pngtest.png` and friends.
use std::path::{Path, PathBuf};

/// The oracle checkout directory (`$LIBPNG_RS_ORACLE`, `<repo>/oracle`, the main checkout's, or the usual home path).
pub fn oracle_dir() -> PathBuf {
    if let Some(p) = std::env::var_os("LIBPNG_RS_ORACLE") {
        return PathBuf::from(p);
    }
    let here = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../oracle");
    if here.join("libpng/png.h").is_file() {
        return here;
    }
    if let Ok(o) = std::process::Command::new("git")
        .arg("-C")
        .arg(env!("CARGO_MANIFEST_DIR"))
        .args(["rev-parse", "--path-format=absolute", "--git-common-dir"])
        .output()
    {
        let common = PathBuf::from(String::from_utf8_lossy(&o.stdout).trim());
        if let Some(main) = common.parent() {
            let d = main.join("oracle");
            if d.join("libpng/png.h").is_file() {
                return d;
            }
        }
    }
    PathBuf::from(std::env::var("HOME").unwrap_or_default()).join("curiva/libpng-rs/oracle")
}

fn collect(dir: &Path, out: &mut Vec<PathBuf>) {
    let Ok(rd) = std::fs::read_dir(dir) else {
        return;
    };
    let mut v: Vec<_> = rd.flatten().map(|e| e.path()).collect();
    v.sort();
    for p in v {
        if p.is_dir() {
            collect(&p, out);
        } else if p.extension().is_some_and(|e| e == "png") {
            out.push(p);
        }
    }
}

/// (name, bytes) of every test PNG: `third_party/pngsuite` (xtask fetch-pngsuite) when present, else the copy under
/// `oracle/libpng/contrib/pngsuite`; plus `contrib/testpngs` and the top-level pngtest/pngbar/pngnow images.
pub fn all_pngs() -> Vec<(String, Vec<u8>)> {
    let oracle = oracle_dir();
    let lp = oracle.join("libpng");
    let mut files = Vec::new();
    let third = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../third_party/pngsuite");
    let main_third = oracle.join("../third_party/pngsuite");
    if third.is_dir() {
        collect(&third, &mut files);
    } else if main_third.is_dir() {
        collect(&main_third, &mut files);
    }
    if files.is_empty() {
        collect(&lp.join("contrib/pngsuite"), &mut files);
    }
    collect(&lp.join("contrib/testpngs"), &mut files);
    for f in ["pngtest.png", "pngbar.png", "pngnow.png"] {
        let p = lp.join(f);
        if p.is_file() {
            files.push(p);
        }
    }
    assert!(
        files.len() > 50,
        "found only {} test PNGs under {}",
        files.len(),
        lp.display()
    );
    files
        .into_iter()
        .map(|p| {
            let name = p
                .strip_prefix(&oracle)
                .unwrap_or(&p)
                .display()
                .to_string()
                .replace('/', "_");
            let b = std::fs::read(&p).unwrap();
            (name, b)
        })
        .collect()
}
