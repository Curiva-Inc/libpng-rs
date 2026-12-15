//! Differential test of `checksum-icc` against the original C `contrib/tools/checksum-icc.c`.
mod common;
use common::*;
use std::path::PathBuf;

fn icc_like(len: usize, seed: u64) -> Vec<u8> {
    let mut rng = Rng(seed | 1);
    let mut v: Vec<u8> = (0..len).map(|_| rng.next() as u8).collect();
    if len >= 132 {
        // plausible header: intent, date
        v[64..68].copy_from_slice(&1u32.to_be_bytes());
        v[24..26].copy_from_slice(&2013u16.to_be_bytes());
        v[26..28].copy_from_slice(&5u16.to_be_bytes());
        v[28..30].copy_from_slice(&17u16.to_be_bytes());
    }
    v
}

/// Drop the MD5/intent/date fields (lines 3 and the front of 4) of every record.
fn mask_header(out: &[u8]) -> Vec<u8> {
    let t = String::from_utf8_lossy(out).into_owned();
    let mut r = String::new();
    let lines: Vec<&str> = t.lines().collect();
    let mut i = 0;
    while i < lines.len() {
        if lines[i].starts_with("PNG_ICC_CHECKSUM") && i + 2 < lines.len() {
            r += lines[i];
            r.push('\n');
            let l3 = lines[i + 2];
            // `   "date", length, "name")` -> keep from the first `", ` on
            r += &l3[l3.find("\", ").unwrap_or(0)..];
            r.push('\n');
            i += 3;
        } else {
            r += lines[i];
            r.push('\n');
            i += 1;
        }
    }
    r.into_bytes()
}

#[test]
fn checksum_icc_matches_c() {
    let c = c_tool("checksum-icc");
    let r = PathBuf::from(env!("CARGO_BIN_EXE_checksum-icc"));
    let mut files: Vec<(String, Vec<u8>)> = Vec::new();
    for len in [0usize, 1, 10, 131, 132, 133, 200, 1000, 70_000, 300_000] {
        for seed in 0..3u64 {
            files.push((format!("icc{len}_{seed}.icc"), icc_like(len, 100 + seed)));
        }
    }
    let mut hi = icc_like(200, 7);
    hi[64] = 0xff; // intent with the top bit set (signed overflow in the C int arithmetic)
    hi[65] = 0xff;
    hi[66] = 0xff;
    hi[67] = 0xfe;
    hi[24] = 0xff;
    hi[25] = 0xff;
    files.push(("hi.icc".into(), hi));
    for (n, d) in corpus().into_iter().take(40) {
        files.push((n.replace('/', "_"), d));
    }

    #[allow(clippy::type_complexity)]
    let mut cases: Vec<(String, Vec<String>, Option<Vec<u8>>, Vec<(String, Vec<u8>)>)> = Vec::new();
    // each file alone, via argument and via stdin
    for (n, d) in &files {
        cases.push((
            format!("arg {n}"),
            vec![n.clone()],
            None,
            vec![(n.clone(), d.clone())],
        ));
        cases.push((format!("stdin {n}"), vec![], Some(d.clone()), vec![]));
    }
    // several files in one invocation
    let all: Vec<_> = files.iter().take(12).cloned().collect();
    cases.push((
        "many".into(),
        all.iter().map(|f| f.0.clone()).collect(),
        None,
        all.clone(),
    ));
    // directory argument (read error EISDIR), then a good file
    cases.push(("dir".into(), vec![".".into()], None, vec![]));
    cases.push((
        "dir then good".into(),
        vec![".".into(), files[3].0.clone()],
        None,
        vec![files[3].clone()],
    ));
    cases.push((
        "good then dir".into(),
        vec![files[3].0.clone(), ".".into()],
        None,
        vec![files[3].clone()],
    ));
    // a missing file makes the C program crash in fclose(NULL)
    cases.push((
        "missing".into(),
        vec!["nonexistent.icc".into()],
        None,
        vec![],
    ));
    cases.push((
        "good then missing".into(),
        vec![files[3].0.clone(), "nonexistent.icc".into()],
        None,
        vec![files[3].clone()],
    ));
    cases.push(("empty name".into(), vec!["".into()], None, vec![]));
    cases.push((
        "file name with spaces/percent".into(),
        vec!["a %s b.icc".into()],
        None,
        vec![("a %s b.icc".into(), icc_like(150, 3))],
    ));
    cases.push(("stdin directory".into(), vec![], None, vec![]));

    let mut bad = Vec::new();
    for (label, args, stdin, put) in &cases {
        let base = scratch("icc");
        let mut res: Vec<Run> = Vec::new();
        for (sub, exe) in [("c", &c), ("r", &r)] {
            let d = base.join(sub);
            std::fs::create_dir_all(&d).unwrap();
            for (n, data) in put {
                std::fs::write(d.join(n), data).unwrap();
            }
            res.push(run_in(&d, exe, "checksum-icc", args, stdin.as_deref()));
        }
        // Inputs shorter than 132 bytes print header fields read from an uninitialised C array (indeterminate):
        // for those only the checksums, length and name are compared.
        let short = (args.is_empty() && stdin.is_none())
            || put.iter().any(|(_, d)| d.len() < 132)
            || stdin.as_ref().is_some_and(|d| d.len() < 132);
        if short {
            for r in res.iter_mut() {
                r.stdout = mask_header(&r.stdout);
            }
        }
        let df = describe_diff(&res[0], &res[1]);
        if !df.is_empty() {
            bad.push(format!("{label} {args:?}:\n{df}"));
        }
        let _ = std::fs::remove_dir_all(&base);
    }
    for b in bad.iter().take(10) {
        eprintln!("MISMATCH {b}");
    }
    assert!(
        bad.is_empty(),
        "{} of {} cases differ",
        bad.len(),
        cases.len()
    );
}
