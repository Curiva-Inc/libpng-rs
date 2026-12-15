//! Differential test of the Rust `readpng` against the original `readpng.c` over the PNG corpora, plus truncated and
//! corrupted variants of every file: stdout, stderr and the exit status must be identical.
mod progsc_util;
use progsc_util::*;

fn check(
    c: &std::path::Path,
    rs: &std::path::Path,
    name: &str,
    data: &[u8],
    cwd: &std::path::Path,
) {
    let a = run(c, &[], data, cwd);
    let b = run(rs, &[], data, cwd);
    assert_eq!(a, b, "{name}: C vs Rust differ\n C: {a:?}\n RS: {b:?}");
}

#[test]
fn readpng_corpus_identical() {
    let c = build_c("readpng");
    let rs = rust_bin!("readpng");
    let cwd = target_dir();
    let files = corpus();
    assert!(files.len() > 100, "corpus too small: {}", files.len());
    let mut n = 0;
    for f in &files {
        let data = std::fs::read(f).unwrap();
        let name = f.display().to_string();
        check(&c, &rs, &name, &data, &cwd);
        n += 1;
        // truncations (a few cut points) and single byte corruptions (a deterministic spread of positions)
        let len = data.len();
        for cut in [
            0,
            8,
            20,
            len / 3,
            len / 2,
            len.saturating_sub(13),
            len.saturating_sub(1),
        ] {
            if cut < len {
                check(
                    &c,
                    &rs,
                    &format!("{name} truncated at {cut}"),
                    &data[..cut],
                    &cwd,
                );
                n += 1;
            }
        }
        let mut seed = 0x9e3779b9u32 ^ (len as u32);
        for _ in 0..4 {
            seed = seed.wrapping_mul(1664525).wrapping_add(1013904223);
            let pos = (seed >> 8) as usize % len;
            let mut d = data.clone();
            d[pos] ^= 1 << (seed & 7);
            check(&c, &rs, &format!("{name} flip at {pos}"), &d, &cwd);
            n += 1;
        }
    }
    eprintln!("readpng: {n} cases identical");
}
