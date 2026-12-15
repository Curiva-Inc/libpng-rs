//! Differential test of the Rust `pngstest` against the original `pngstest.c`: the CMake `ctest` argument sets
//! (`pngstest-*` over `contrib/testpngs`) plus extra option sets (file / stdio / memory transport, strides, verbose,
//! accumulate, preserve, bad input, bad options, name lists on stdin ...).  stdout, stderr, the exit status and the
//! files left in the working directory must be identical.
mod progsc_util;
use progsc_util::*;
use std::path::PathBuf;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};

struct Case {
    tag: String,
    args: Vec<String>,
    stdin: Vec<u8>,
}

fn case(tag: &str, args: Vec<String>) -> Case {
    Case {
        tag: tag.into(),
        args,
        stdin: Vec::new(),
    }
}

fn s(v: &[&str]) -> Vec<String> {
    v.iter().map(|x| x.to_string()).collect()
}

fn testpngs() -> Vec<PathBuf> {
    png_files(&[oracle_src().join("contrib/testpngs")])
}

fn name(p: &std::path::Path) -> String {
    p.file_name().unwrap().to_string_lossy().into_owned()
}

/// The `ctest` groups of CMakeLists.txt: (test name, extra args, files).
fn ctest_groups() -> Vec<(String, Vec<String>, Vec<PathBuf>)> {
    let all = testpngs();
    let sel = |f: &dyn Fn(&str) -> bool| -> Vec<PathBuf> {
        all.iter().filter(|p| f(&name(p))).cloned().collect()
    };
    let alpha = |n: &str| n.contains("alpha");
    let mut v = Vec::new();
    for (tag, pat) in [("1.8", "-1.8"), ("linear", "-linear"), ("sRGB", "-sRGB")] {
        v.push((
            format!("{tag}-none"),
            vec![],
            sel(&|n| n.contains(pat) && !alpha(n)),
        ));
        v.push((
            format!("{tag}-alpha"),
            vec![],
            sel(&|n| n.contains(pat) && alpha(n)),
        ));
    }
    let plain = |n: &str| !n.contains("-1.8") && !n.contains("-linear") && !n.contains("-sRGB");
    v.push(("none-none".into(), vec![], sel(&|n| plain(n) && !alpha(n))));
    v.push(("none-alpha".into(), vec![], sel(&|n| plain(n) && alpha(n))));
    let neg = [
        "gray-1.png",
        "gray-16-linear.png",
        "rgb-8-linear.png",
        "rgb-16-linear.png",
        "palette-8-tRNS.png",
        "gray-alpha-8-linear.png",
        "gray-alpha-16-linear.png",
        "rgb-alpha-8-1.8.png",
        "rgb-alpha-8-sRGB.png",
        "rgb-alpha-16-linear.png",
    ];
    let negf: Vec<PathBuf> = neg
        .iter()
        .map(|n| oracle_src().join("contrib/testpngs").join(n))
        .collect();
    v.push((
        "large-stride".into(),
        s(&["--stride-extra", "33000"]),
        vec![oracle_src().join("contrib/testpngs/rgb-alpha-16-linear.png")],
    ));
    v.push((
        "negative-stride".into(),
        s(&["--negative-stride"]),
        negf.clone(),
    ));
    v.push((
        "negative-stride-extra".into(),
        s(&["--negative-stride", "--stride-extra", "7"]),
        negf,
    ));
    v
}

fn run_cases(cases: Vec<Case>) {
    let c = build_c("pngstest");
    let rs = rust_bin!("pngstest");
    let cases = Arc::new(cases);
    let next = Arc::new(AtomicUsize::new(0));
    let fails: Arc<Mutex<Vec<String>>> = Arc::new(Mutex::new(Vec::new()));
    let mut hs = Vec::new();
    for _ in 0..4 {
        let (cases, next, fails, c, rs) = (
            cases.clone(),
            next.clone(),
            fails.clone(),
            c.clone(),
            rs.clone(),
        );
        hs.push(std::thread::spawn(move || loop {
            let i = next.fetch_add(1, Ordering::SeqCst);
            if i >= cases.len() {
                break;
            }
            let k = &cases[i];
            let ((ca, cf), (ra, rf)) = run_pair(&c, &rs, &format!("{}{i}", k.tag), &k.stdin, &|_| k.args.clone());
            // the program name appears in some messages (argv[0])
            let fix = |o: &Out, prog: &std::path::Path| {
                let mut o = o.clone();
                o.stderr = String::from_utf8_lossy(&o.stderr).replace(&prog.display().to_string(), "PROG").into_bytes();
                o
            };
            let (ca, ra) = (fix(&ca, &c), fix(&ra, &rs));
            if ca != ra || cf != rf {
                let tail = |b: &[u8]| String::from_utf8_lossy(&b[b.len().saturating_sub(600)..]).into_owned();
                fails.lock().unwrap().push(format!(
                    "{} {:?}\n  C : code {:?}\n  RS: code {:?}\n  C  stdout tail: {}\n  RS stdout tail: {}\n  C  stderr: {}\n  RS stderr: {}\n  files equal: {}",
                    k.tag, k.args, ca.code, ra.code, tail(&ca.stdout), tail(&ra.stdout), tail(&ca.stderr), tail(&ra.stderr), cf == rf
                ));
            }
        }));
    }
    for h in hs {
        h.join().unwrap();
    }
    let f = fails.lock().unwrap();
    assert!(
        f.is_empty(),
        "{} of {} cases differ:\n{}",
        f.len(),
        cases.len(),
        f.join("\n")
    );
    eprintln!("pngstest: {} cases identical", cases.len());
}

#[test]
fn pngstest_ctest_sets() {
    let mut cases = Vec::new();
    for (tag, extra, files) in ctest_groups() {
        assert!(!files.is_empty(), "no files for {tag}");
        let mut a = vec![
            "--tmpfile".to_string(),
            format!("{tag}-"),
            "--log".to_string(),
        ];
        let mut e = extra.clone();
        // the CMake command line order is `--stride-extra N --tmpfile ... --log`
        e.append(&mut a);
        e.extend(files.iter().map(|f| f.display().to_string()));
        cases.push(case(&format!("ctest-{tag}"), e));
    }
    run_cases(cases);
}

#[test]
fn pngstest_extra_options() {
    let t = oracle_src().join("contrib/testpngs");
    let f = |n: &str| t.join(n).display().to_string();
    let some = [
        f("gray-8.png"),
        f("palette-4-tRNS.png"),
        f("rgb-alpha-16-linear.png"),
        f("gray-alpha-8-sRGB.png"),
        f("rgb-8-1.8.png"),
        f("palette-8-linear-tRNS.png"),
    ];
    let mut cases = Vec::new();
    let optsets: Vec<Vec<&str>> = vec![
        vec!["--file"],
        vec!["--stdio"],
        vec!["--file", "--stdio"],
        vec!["--memory", "--name"],
        vec!["--verbose"],
        vec!["--file", "--verbose", "--slow"],
        vec!["--stdio", "--verbose", "--nostrict"],
        vec!["--sRGB-16bit"],
        vec!["--sRGB-16bit", "--stdio", "--verbose"],
        vec!["--noreseed", "--keep-going"],
        vec!["--fault-gbg-warning"],
        vec!["--stride-extra", "5", "--stdio"],
        vec!["--negative-stride", "--file", "--stride-extra", "3"],
        vec!["--preserve", "--file"],
        vec!["--preserve", "--tmpfile", "keep-"],
        vec!["--redundant"],
        vec![
            "+sRGB-gray",
            "+linear-rgb+alpha",
            "+color-mapped-sRGB-rgb",
            "+6",
            "+color-mapped-alpha+linear-bgr",
            "--verbose",
        ],
        vec!["+bogus-format"],
        vec!["+99"],
        vec!["--accumulate"],
        vec!["--accumulate", "--fresh"],
        vec!["--fresh"],
    ];
    for (i, o) in optsets.iter().enumerate() {
        let mut a = s(o);
        a.push("--log".into());
        a.extend(some.iter().cloned());
        cases.push(case(&format!("opt{i}"), a));
    }
    // --touch on success and on failure
    cases.push(case(
        "touch-ok",
        [s(&["--touch", "done.txt", "--log"]), vec![f("gray-8.png")]].concat(),
    ));
    cases.push(case(
        "touch-fail",
        [
            s(&["--touch", "done.txt", "--log"]),
            vec![f("nonexistent.png")],
        ]
        .concat(),
    ));
    // no --log: first failure exits 1 immediately
    cases.push(case("nolog-ok", vec![f("gray-8.png")]));
    cases.push(case(
        "nolog-missing",
        vec![f("nonexistent.png"), f("gray-8.png")],
    ));
    cases.push(case(
        "log-missing-and-ok",
        [s(&["--log"]), vec![f("nonexistent.png"), f("gray-8.png")]].concat(),
    ));
    // argument errors (exit 99)
    for (i, a) in [
        s(&["--stride-extra"]),
        s(&["--stride-extra", "70000", "x"]),
        s(&["--stride-extra", "abc", "x"]),
        s(&["--tmpfile"]),
        s(&["--tmpfile", "0123456789012345678901234567890"]),
        s(&["--touch"]),
        s(&["--bogus"]),
        s(&["-x"]),
        s(&["--stride-extra", "0x10", "--log"]),
    ]
    .into_iter()
    .enumerate()
    {
        cases.push(case(&format!("argerr{i}"), a));
    }
    // bad input files: the badpal set, the whole PngSuite, and truncated / corrupted variants written to target/
    let mut bad: Vec<String> = png_files(&[
        oracle_src().join("contrib/testpngs/badpal"),
        oracle_src().join("contrib/pngsuite"),
    ])
    .iter()
    .map(|p| p.display().to_string())
    .collect();
    let vdir = target_dir().join("progs-c-data");
    std::fs::create_dir_all(&vdir).unwrap();
    for (k, src) in [
        "gray-8.png",
        "palette-4-tRNS.png",
        "rgb-alpha-16-linear.png",
        "gray-alpha-8-sRGB.png",
    ]
    .iter()
    .enumerate()
    {
        let data = std::fs::read(t.join(src)).unwrap();
        let mut trunc = data.clone();
        trunc.truncate(data.len() / 2);
        let tp = vdir.join(format!("trunc{k}.png"));
        std::fs::write(&tp, trunc).unwrap();
        bad.push(tp.display().to_string());
        let mut flip = data.clone();
        let pos = data.len() / 3;
        flip[pos] ^= 0x10;
        let fp = vdir.join(format!("flip{k}.png"));
        std::fs::write(&fp, flip).unwrap();
        bad.push(fp.display().to_string());
    }
    assert!(!bad.is_empty());
    let mut a = s(&["--log", "--nostrict"]);
    a.extend(bad.iter().cloned());
    cases.push(case("pngsuite-corrupt", a));
    let mut a = s(&["--log", "--stdio"]);
    a.extend(bad.iter().cloned());
    cases.push(case("pngsuite-corrupt-stdio", a));
    cases.push(case("devnull", s(&["--log", "/dev/null"])));
    cases.push(case("dir", s(&["--log", "/"])));
    cases.push(case(
        "pngtest",
        s(&[
            "--log",
            "--nostrict",
            &oracle_src().join("pngtest.png").display().to_string(),
        ]),
    ));
    run_cases(cases);
}

#[test]
fn pngstest_stdin_name_lists() {
    let t = oracle_src().join("contrib/testpngs");
    let g = t.join("gray-8.png").display().to_string();
    let p = t.join("palette-2-tRNS.png").display().to_string();
    let mut cases = Vec::new();
    let mk = |tag: &str, args: &[&str], stdin: Vec<u8>| Case {
        tag: tag.into(),
        args: s(args),
        stdin,
    };
    cases.push(mk(
        "stdin-nl",
        &["--log", "-"],
        format!("{g}\n{p}\n").into_bytes(),
    ));
    cases.push(mk(
        "stdin-nl-nofinal",
        &["--log", "-"],
        format!("{g}\n{p}").into_bytes(),
    ));
    cases.push(mk(
        "stdin-nul",
        &["--log", "-0"],
        format!("{g}\0{p}\0").into_bytes(),
    ));
    cases.push(mk("stdin-empty", &["--log", "-"], Vec::new()));
    cases.push(mk(
        "stdin-blank-lines",
        &["--log", "-"],
        format!("\n\n{g}\n\n").into_bytes(),
    ));
    cases.push(mk("stdin-long-name", &["--log", "-"], vec![b'a'; 5000]));
    cases.push(mk(
        "stdin-long-name-nl",
        &["--log", "-"],
        [vec![b'a'; 5000], b"\n".to_vec()].concat(),
    ));
    cases.push(mk(
        "stdin-then-file",
        &["--log", "-", &g],
        format!("{p}\n").into_bytes(),
    ));
    run_cases(cases);
}
