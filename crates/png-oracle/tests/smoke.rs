use png_oracle::*;

fn pngtest() -> Vec<u8> {
    let home = std::env::var("HOME").unwrap();
    let mut p = std::path::PathBuf::from(&home).join("curiva/libpng-rs/oracle/libpng/pngtest.png");
    if let Ok(o) = std::env::var("LIBPNG_RS_ORACLE") {
        p = std::path::PathBuf::from(o).join("libpng/pngtest.png");
    }
    std::fs::read(p).unwrap()
}

#[test]
fn read_all_variants() {
    let data = pngtest();
    let base = {
        let c = ReadCase {
            data: data.clone(),
            mode: RM_ROWS,
            arg: RV_ROW,
            // without interlace handling libpng hands out rows whose tail is uninitialised heap memory
            post: vec![Op::new(png_oracle::ops::OP_INTERLACE_HANDLING)],
            ..Default::default()
        };
        read_session(Variant::Default, &c)
    };
    assert!(base.contains("\nDONE\n"), "{base}");
    let full = read_session(
        Variant::Full,
        &ReadCase {
            data: data.clone(),
            mode: RM_ROWS,
            arg: RV_ROW,
            // without interlace handling libpng hands out rows whose tail is uninitialised heap memory
            post: vec![Op::new(png_oracle::ops::OP_INTERLACE_HANDLING)],
            ..Default::default()
        },
    );
    for v in Variant::ALL {
        let c = ReadCase {
            data: data.clone(),
            mode: RM_ROWS,
            arg: RV_ROW,
            // without interlace handling libpng hands out rows whose tail is uninitialised heap memory
            post: vec![Op::new(png_oracle::ops::OP_INTERLACE_HANDLING)],
            ..Default::default()
        };
        // scalar and SIMD builds of one configuration must agree; Default and Full legitimately differ
        let reference = if v.is_full() {
            full.as_str()
        } else {
            base.as_str()
        };
        assert_eq!(read_session(v, &c), reference, "variant {}", v.name());
    }
    let prog = read_session(
        Variant::Default,
        &ReadCase {
            data,
            mode: RM_PROG,
            arg: 100,
            ..Default::default()
        },
    );
    assert!(prog.contains("PE\n") && prog.contains("DONE"), "{prog}");
}

#[test]
fn write_and_simple() {
    let w = WriteCase {
        width: 4,
        height: 3,
        color_type: 2,
        bit_depth: 8,
        pix: (0..36).collect(),
        row_stride: 12,
        ..Default::default()
    };
    let r = write_session(Variant::Default, &w);
    assert!(r.trace.contains("DONE"), "{}", r.trace);
    assert_eq!(&r.bytes[..8], &[137, 80, 78, 71, 13, 10, 26, 10]);
    let t = simple_read(
        Variant::Default,
        &SimpleReadCase {
            data: r.bytes.clone(),
            format: 0xFFFF_FFFF,
            set_flags: 0xFFFF_FFFF,
            stride_mode: 1,
            ..Default::default()
        },
    );
    assert!(t.contains("SR finish ret=1"), "{t}");
    let sw = simple_write(
        Variant::Default,
        &SimpleWriteCase {
            width: 2,
            height: 2,
            format: 3,
            buffer: vec![1; 12],
            ..Default::default()
        },
    );
    assert!(sw.bytes.len() > 8, "{}", sw.trace);
}
