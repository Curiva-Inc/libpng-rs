//! The `fetch-*` commands: pinned third-party sources and test data.

use crate::util::*;
use std::fs;
use std::path::Path;
use std::process::Command;

/// libpng v1.6.59 and zlib v1.3.1 (tag, pinned commit).
pub const LIBPNG_TAG: &str = "v1.6.59";
pub const LIBPNG_COMMIT: &str = "cd952f49f95bb27154ae77dbb103032d95f6e580";
pub const ZLIB_TAG: &str = "v1.3.1";
pub const ZLIB_COMMIT: &str = "51b7f2abdade71cd9bb0e7a373ef2610ec6f9daf";

/// The full PngSuite (Willem van Schaik, 2017jul19 release) and the SHA-256 of its tarball.
pub const PNGSUITE_URL: &str = "http://www.schaik.com/pngsuite/PngSuite-2017jul19.tgz";
pub const PNGSUITE_SHA256: &str =
    "0294b244c95a8342c01b00010cf34abdcabc7c6a34fd0fe1bd963917537bfdc8";
/// Number of `.png` files in that tarball.
pub const PNGSUITE_PNG_COUNT: usize = 176;

fn expect_no_args(cmd: &str, args: &[String]) -> Result<()> {
    if args.is_empty() {
        Ok(())
    } else {
        Err(format!("{cmd}: takes no arguments (got {args:?})"))
    }
}

fn fetch_pinned(dest: &Path, url: &str, tag: &str, commit: &str) -> Result<()> {
    if dest.join(".git").exists() {
        if rev_parse(dest).ok().as_deref() == Some(commit) {
            println!("{} already at {commit} ({tag})", dest.display());
            return Ok(());
        }
        let refspec = format!("refs/tags/{tag}:refs/tags/{tag}");
        let _ = succeeds(git(dest).args(["fetch", "-q", "--depth", "1", "origin", &refspec]));
        run(git(dest).args(["checkout", "-q", commit]))?;
    } else {
        fs::create_dir_all(dest.parent().expect("oracle subdirectory has a parent"))
            .ctx("mkdir oracle")?;
        run(Command::new("git")
            .args(["clone", "-q", "--branch", tag, "--depth", "1", url])
            .arg(dest))?;
    }
    let got = rev_parse(dest)?;
    if got != commit {
        return Err(format!(
            "{}: expected {commit} for {tag}, found {got}",
            dest.display()
        ));
    }
    println!("{} at {got} ({tag})", dest.display());
    Ok(())
}

/// The pinned C originals: libpng into `<oracle>/libpng`, zlib into `<oracle>/zlib`. `<oracle>` is
/// `$LIBPNG_RS_ORACLE` or the main checkout's `oracle/` (shared by every worktree).
pub fn oracle(args: &[String]) -> Result<()> {
    expect_no_args("fetch-oracle", args)?;
    let dir = oracle_dir();
    fetch_pinned(
        &dir.join("libpng"),
        "https://github.com/pnggroup/libpng.git",
        LIBPNG_TAG,
        LIBPNG_COMMIT,
    )?;
    fetch_pinned(
        &dir.join("zlib"),
        "https://github.com/madler/zlib.git",
        ZLIB_TAG,
        ZLIB_COMMIT,
    )?;
    Ok(())
}

fn count_pngs(dir: &Path) -> Result<usize> {
    Ok(glob_ext(dir, "png")?.len())
}

/// The full PngSuite into `third_party/pngsuite` (download verified by SHA-256); if the download is impossible, the
/// subset shipped in `oracle/libpng/contrib/pngsuite` (valid because the oracle checkout is pinned to a commit).
pub fn pngsuite(args: &[String]) -> Result<()> {
    expect_no_args("fetch-pngsuite", args)?;
    let dest = root().join("third_party/pngsuite");
    let tmp = root().join("target/xtask-tmp/pngsuite");
    if tmp.exists() {
        fs::remove_dir_all(&tmp).ctx("clean pngsuite temp dir")?;
    }
    let extract = tmp.join("x");
    fs::create_dir_all(&extract).ctx("mkdir pngsuite temp dir")?;
    let tgz = tmp.join("PngSuite.tgz");
    let downloaded = curl(PNGSUITE_URL, &tgz, Some(120)).and_then(|()| {
        verify_sha256(&tgz, PNGSUITE_SHA256)?;
        run(Command::new("tar")
            .arg("-xzf")
            .arg(&tgz)
            .arg("-C")
            .arg(&extract))?;
        let n = count_pngs(&extract)?;
        if n != PNGSUITE_PNG_COUNT {
            return Err(format!(
                "PngSuite tarball holds {n} PNGs, expected {PNGSUITE_PNG_COUNT}"
            ));
        }
        Ok(())
    });
    let (src, what) = match downloaded {
        Ok(()) => (extract.clone(), "full PngSuite 2017jul19".to_string()),
        Err(e) => {
            eprintln!("warning: cannot use {PNGSUITE_URL}: {e}");
            let lp = oracle_libpng()?;
            let have = rev_parse(&lp)?;
            if have != LIBPNG_COMMIT {
                return Err(format!(
                    "fallback needs the oracle libpng at {LIBPNG_COMMIT}, found {have}"
                ));
            }
            (
                lp.join("contrib/pngsuite"),
                "libpng contrib/pngsuite subset (fallback)".to_string(),
            )
        }
    };
    if dest.exists() {
        fs::remove_dir_all(&dest).ctx("clean third_party/pngsuite")?;
    }
    fs::create_dir_all(&dest).ctx("mkdir third_party/pngsuite")?;
    let mut n = 0;
    for p in sorted_entries(&src)? {
        if p.is_file() {
            let name = p.file_name().expect("entry has a name");
            fs::copy(&p, dest.join(name)).ctx(format!("copy {}", p.display()))?;
            if p.extension().is_some_and(|e| e == "png") {
                n += 1;
            }
        }
    }
    fs::write(dest.join("SOURCE"), format!("{what}\n")).ctx("write SOURCE")?;
    println!("pngsuite: {n} PNGs from {what} -> {}", dest.display());
    let _ = fs::remove_dir_all(&tmp);
    Ok(())
}
