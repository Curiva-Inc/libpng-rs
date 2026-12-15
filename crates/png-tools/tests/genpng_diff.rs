//! Differential test: Rust `genpng` against the original C `contrib/tools/genpng.c`.
mod toolsb_common;
use toolsb_common::*;

const COLORS: &[&str] = &[
    "black", "white", "red", "green", "yellow", "blue", "brown", "purple", "pink", "orange",
    "gray", "cyan",
];
const SHAPES: &[&str] = &["circle", "square", "line"];

fn num(rng: &mut Rng, lim: f64) -> String {
    match rng.below(8) {
        0 => format!("{}", rng.below(lim as usize + 1)),
        1 => format!("{:.3}", (rng.below(100000) as f64) / 100000.0 * lim),
        2 => format!("-{:.2}", (rng.below(1000) as f64) / 100.0),
        _ => format!("{:.2}", (rng.below(100000) as f64) / 100000.0 * lim * 1.2),
    }
}

fn random_shape(rng: &mut Rng, w: f64, h: f64) -> Vec<String> {
    let shape = SHAPES[rng.below(3)];
    let width = if shape == "line" || rng.below(2) == 0 {
        match rng.below(3) {
            0 => format!("{}", 1 + rng.below(12)),
            1 => format!("{:.2}", 0.1 + rng.below(1000) as f64 / 100.0),
            _ => format!("{}", 5 + rng.below(30)),
        }
    } else {
        "filled".to_string()
    };
    vec![
        COLORS[rng.below(COLORS.len())].to_string(),
        width,
        shape.to_string(),
        num(rng, w),
        num(rng, h),
        num(rng, w),
        num(rng, h),
    ]
}

#[test]
fn genpng_random_images() {
    let mut rng = Rng(0x1234_5678_9abc_def1);
    let mut cases = Vec::new();
    for n in 0..300 {
        let w = 1 + rng.below(64);
        let h = 1 + rng.below(64);
        let mut a: Vec<String> = Vec::new();
        if n % 2 == 1 {
            a.push("--8bit".into());
        }
        a.push(w.to_string());
        a.push(h.to_string());
        for _ in 0..(1 + rng.below(6)) {
            a.extend(random_shape(&mut rng, w as f64, h as f64));
        }
        cases.push(Case {
            tool: "genpng",
            args: a,
            stdin: None,
            setup: None,
        });
    }
    check_all(cases);
}

#[test]
fn genpng_documented_examples() {
    let mut cases = Vec::new();
    for e in [
        &["64", "64", "red", "filled", "circle", "8", "8", "56", "56"][..],
        &[
            "32", "40", "blue", "3", "square", "4", "4", "28", "36", "green", "filled", "line",
            "0", "0", "1", "1",
        ][..],
        &[
            "50", "50", "yellow", "6", "line", "5", "5", "45", "40", "cyan", "filled", "circle",
            "10", "10", "30", "30",
        ],
        &[
            "30", "30", "white", "filled", "square", "5", "5", "25", "25", "brown", "filled",
            "circle", "0", "0", "30", "30",
        ],
        &[
            "16", "16", "pink", "2", "circle", "1", "1", "15", "15", "orange", "2.5", "square",
            "3", "3", "13", "13", "gray", "1", "line", "0", "8", "16", "8",
        ],
        &[
            "20", "20", "red", "filled", "square", "-5", "-5", "10", "10", "green", "filled",
            "square", "5", "5", "25", "25",
        ],
        &[
            "20", "20", "red", "filled", "circle", "0x4", "4e0", "1.6e1", "0x1.8p4",
        ],
        &["1", "1"],
        &["1", "1", "black", "filled", "square", "0", "0", "1", "1"],
        &["7", "3", "purple", "1", "square", "1", "1", "6", "2"],
    ] {
        cases.push(case("genpng", e));
        let mut v = vec!["--8bit"];
        v.extend_from_slice(e);
        cases.push(case("genpng", &v));
    }
    check_all(cases);
}

#[test]
fn genpng_errors_and_usage() {
    check_all(vec![
        case("genpng", &[]),
        case("genpng", &["10"]),
        case("genpng", &["--8bit"]),
        case("genpng", &["--8bit", "10"]),
        case("genpng", &["0", "10"]),
        case("genpng", &["10", "0"]),
        case("genpng", &["x", "10"]),
        case("genpng", &["10", "-3"]),
        case("genpng", &["10", "10x"]),
        case("genpng", &["2147483648", "1"]),
        case("genpng", &["", "1"]),
        case("genpng", &["+5", " 6"]),
        case("genpng", &["0x10", "010"]),
        case("genpng", &["8", "8", "red"]),
        case(
            "genpng",
            &["8", "8", "red", "filled", "circle", "0", "0", "8"],
        ),
        case(
            "genpng",
            &[
                "8", "8", "red", "filled", "circle", "0", "0", "8", "8", "extra",
            ],
        ),
        case(
            "genpng",
            &["8", "8", "mauve", "filled", "circle", "0", "0", "8", "8"],
        ),
        case(
            "genpng",
            &["8", "8", "red", "wide", "circle", "0", "0", "8", "8"],
        ),
        case(
            "genpng",
            &["8", "8", "red", "-1", "circle", "0", "0", "8", "8"],
        ),
        case(
            "genpng",
            &["8", "8", "red", "0", "circle", "0", "0", "8", "8"],
        ),
        case(
            "genpng",
            &["8", "8", "red", "", "circle", "0", "0", "8", "8"],
        ),
        case(
            "genpng",
            &["8", "8", "red", "filled", "triangle", "0", "0", "8", "8"],
        ),
        case(
            "genpng",
            &["8", "8", "red", "filled", "line", "0", "0", "8", "8"],
        ),
        case(
            "genpng",
            &["8", "8", "red", "filled", "circle", "a", "0", "8", "8"],
        ),
        case(
            "genpng",
            &["8", "8", "red", "filled", "circle", "0", "0", "8", "8x"],
        ),
        case(
            "genpng",
            &["8", "8", "red", "filled", "circle", "", "", "8", "8"],
        ),
        case(
            "genpng",
            &["8", "8", "red", "filled", "circle", "inf", "nan", "8", "8"],
        ),
        case(
            "genpng",
            &["8", "8", "red", "1e999", "square", "0", "0", "8", "8"],
        ),
        case("genpng", &["--8bit", "--8bit", "4", "4"]),
        case("genpng", &["4", "4", "--8bit"]),
    ]);
}

#[test]
fn genpng_many_shapes() {
    // more than 256 shapes: only the first 256 are parsed, the rest are 'too many arguments'
    let mut a: Vec<String> = vec!["4".into(), "4".into()];
    for _ in 0..257 {
        a.extend(["red", "filled", "square", "0", "0", "4", "4"].map(String::from));
    }
    let (c, r) = run_pair(&Case {
        tool: "genpng",
        args: a,
        stdin: None,
        setup: None,
    });
    assert_eq!(diff(&c, &r), None);
    let mut a: Vec<String> = vec!["4".into(), "4".into()];
    for _ in 0..256 {
        a.extend(["red", "filled", "square", "0", "0", "4", "4"].map(String::from));
    }
    let (c, r) = run_pair(&Case {
        tool: "genpng",
        args: a,
        stdin: None,
        setup: None,
    });
    assert_eq!(diff(&c, &r), None);
}

#[test]
fn genpng_width_times_8_wraps() {
    // `8*width` wraps to 0 in 32-bit arithmetic: the C then divides by zero, which is undefined (the oracle build
    // crashes in a heap overflow); the port reports "too big" like the aarch64 `udiv` semantics would.
    let (_, r) = run_pair(&case("genpng", &["536870912", "2"]));
    assert_eq!(r.status, Some(1));
    assert_eq!(r.stderr, b"genpng: image buffer would be too big");
}
