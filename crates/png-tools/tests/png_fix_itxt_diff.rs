//! Differential test of `png-fix-itxt` against the original C `contrib/tools/png-fix-itxt.c`.
mod common;
use common::*;
use std::path::PathBuf;

fn itxt_chunk(len_field_delta: i64, text_len: usize, good_crc: bool) -> Vec<u8> {
    let mut data = b"Comment\0\0\0\0\0".to_vec();
    data.extend((0..text_len).map(|i| b'a' + (i % 26) as u8));
    let mut v = Vec::new();
    let l = (data.len() as i64 + len_field_delta).max(0) as u32;
    v.extend_from_slice(&l.to_be_bytes());
    let mut body = b"iTXt".to_vec();
    body.extend_from_slice(&data);
    v.extend_from_slice(&body);
    let mut c = crc32(&body);
    if !good_crc {
        c ^= 0x1234;
    }
    v.extend_from_slice(&c.to_be_bytes());
    v
}

fn with_chunks(base: &[u8], extra: &[Vec<u8>], at_end: bool) -> Vec<u8> {
    let ch = parse_chunks(base);
    let mut d = base.to_vec();
    if let Some(&(o, _, _)) = ch.last() {
        let at = if at_end {
            o
        } else {
            ch.get(1).map(|c| c.0).unwrap_or(o)
        };
        let mut ins = Vec::new();
        for e in extra {
            ins.extend_from_slice(e);
        }
        d.splice(at..at, ins);
    }
    d
}

#[test]
fn itxt_fixer_matches_c() {
    let c = c_tool("png-fix-itxt");
    let r = PathBuf::from(env!("CARGO_BIN_EXE_png-fix-itxt"));
    let suite = corpus();
    let base = suite
        .iter()
        .find(|(n, _)| n.ends_with("basn2c08.png"))
        .unwrap()
        .1
        .clone();
    let mut inputs: Vec<(String, Vec<u8>)> =
        suite.iter().map(|(n, d)| (n.clone(), d.clone())).collect();
    for delta in [-30i64, -5, -1, 0, 1, 7, 100] {
        for text in [0usize, 1, 10, 300, 4000] {
            for good in [true, false] {
                for end in [true, false] {
                    inputs.push((
                        format!("itxt d{delta} t{text} {good} {end}"),
                        with_chunks(
                            &base,
                            &[itxt_chunk(delta, text, good), itxt_chunk(0, 3, true)],
                            end,
                        ),
                    ));
                }
            }
        }
    }
    // huge iTXt (> MAX_LENGTH), length field that never matches within the limit
    inputs.push((
        "itxt huge".into(),
        with_chunks(&base, &[itxt_chunk(0, 600_000, true)], true),
    ));
    inputs.push((
        "itxt huge hunt".into(),
        with_chunks(&base, &[itxt_chunk(-100, 499_000, true)], true),
    ));
    inputs.push((
        "itxt hunt to limit".into(),
        with_chunks(&base, &[itxt_chunk(-1000, 499_980, false)], true),
    ));
    // empty / tiny / truncated at every offset of a small file
    inputs.push(("empty".into(), vec![]));
    for n in 0..9 {
        inputs.push((format!("sig prefix {n}"), base[..n].to_vec()));
    }
    let small = with_chunks(&base[..base.len().min(200)], &[], true);
    let full = with_chunks(&base, &[itxt_chunk(-3, 20, true)], true);
    for n in (0..full.len())
        .step_by(7)
        .chain(full.len() - 13..full.len())
    {
        inputs.push((format!("trunc {n}"), full[..n].to_vec()));
    }
    inputs.push(("small".into(), small));
    inputs.push((
        "trailing garbage".into(),
        [full.clone(), vec![1, 2, 3, 4, 5]].concat(),
    ));
    for seed in 0..400u64 {
        inputs.push((format!("mut{seed}"), mutate(&full, seed)));
    }

    let d = scratch("itxt");
    let mut bad = Vec::new();
    for (name, data) in &inputs {
        let a = run_in(&d, &c, "png-fix-itxt", &[], Some(data));
        let b = run_in(&d, &r, "png-fix-itxt", &[], Some(data));
        let df = describe_diff(&a, &b);
        if !df.is_empty() {
            bad.push(format!("{name}:\n{df}"));
        }
    }
    for b in bad.iter().take(10) {
        eprintln!("MISMATCH {b}");
    }
    assert!(
        bad.is_empty(),
        "{} of {} inputs differ",
        bad.len(),
        inputs.len()
    );
    eprintln!("png-fix-itxt: {} inputs identical", inputs.len());
}

/// The fixer really repairs a bad length (sanity of the construction).
#[test]
fn itxt_fix_actually_fixes() {
    let r = PathBuf::from(env!("CARGO_BIN_EXE_png-fix-itxt"));
    let suite = corpus();
    let base = suite
        .iter()
        .find(|(n, _)| n.ends_with("basn2c08.png"))
        .unwrap()
        .1
        .clone();
    let bad = with_chunks(&base, &[itxt_chunk(-4, 50, true)], true);
    let good = with_chunks(&base, &[itxt_chunk(0, 50, true)], true);
    let d = scratch("itxt-fix");
    let o = run_in(&d, &r, "png-fix-itxt", &[], Some(&bad));
    assert_eq!(o.stdout, good);
}
