// Differential tests of deflate against the ORIGINAL C zlib 1.3.1 (compiled by tests/support, driven through
// `zdrv`): the same scripted calls run against both and every response (return code, consumed / produced counts,
// output bytes, total_in/out, adler, data_type, msg) must be identical, which makes the compressed output
// byte-identical.
mod support;
use rs_zlib::*;
use support::*;

const WBITS: [i32; 26] = [
    8, 9, 10, 11, 12, 13, 14, 15, -8, -9, -10, -11, -12, -13, -14, -15, 24, 25, 26, 27, 28, 29, 30,
    31, 15, 15,
];

/// One random deflate case: init + optional dictionary/tune/prime + the planned call sequence + end.
fn plan_case(
    p: &mut Planner,
    slot: u8,
    rng: &mut Rng,
    corpus: &[(String, Vec<u8>)],
    label: &mut String,
) {
    let (name, data) = random_input(rng, corpus);
    let mut level = rng.below(11) as i64 - 1; // -1..=9
    let mut strategy = rng.below(5) as i64;
    let mut wbits = WBITS[rng.below(WBITS.len() as u64) as usize] as i64;
    let mut mem = 1 + rng.below(9) as i64;
    if rng.below(40) == 0 {
        // out-of-range parameters: the error code must match too
        match rng.below(4) {
            0 => level = 10 + rng.below(3) as i64,
            1 => strategy = 5 + rng.below(3) as i64,
            2 => wbits = [7, 16, 32, -16, 0, 40][rng.below(6) as usize],
            _ => mem = [0, 10, 11][rng.below(3) as usize],
        }
    }
    *label = format!(
        "{name} len {} level {level} strategy {strategy} wbits {wbits} mem {mem}",
        data.len()
    );
    let r = p.push(Op::new(DINIT, slot, &[level, 8, wbits, mem, strategy], &[]));
    if r.ret != 0 {
        return;
    }
    if rng.below(6) == 0 {
        let dl = rng.below(3000) as usize;
        let dict: Vec<u8> = (0..dl)
            .map(|i| data.get(i * 3 % data.len().max(1)).copied().unwrap_or(0))
            .collect();
        p.push(Op::new(DSETDICT, slot, &[], &dict));
    }
    if rng.below(8) == 0 {
        p.push(Op::new(
            DTUNE,
            slot,
            &[
                1 + rng.below(40) as i64,
                1 + rng.below(300) as i64,
                1 + rng.below(300) as i64,
                1 + rng.below(4000) as i64,
            ],
            &[],
        ));
    }
    if rng.below(12) == 0 {
        p.push(Op::new(
            DPRIME,
            slot,
            &[1 + rng.below(16) as i64, rng.below(65536) as i64],
            &[],
        ));
    }
    if rng.below(10) == 0 {
        p.push(Op::new(DBOUND, slot, &[data.len() as i64], &[]));
    }
    let mix = if rng.below(2) == 0 {
        FlushMix::Plain
    } else {
        FlushMix::Mixed
    };
    let finish = rng.below(8) != 0;
    plan_deflate(p, slot, data, rng, mix, finish);
    if rng.below(5) == 0 {
        p.push(Op::new(DPENDING, slot, &[], &[]));
    }
    p.push(Op::new(DEND, slot, &[], &[]));
}

#[test]
fn param_sweep_2400_seeded_cases() {
    let corpus = big_corpus();
    let mut rng = Rng(0x5eed_0001_dead_beef);
    let (batches, per_batch) = (60, 40);
    let mut total = 0;
    for b in 0..batches {
        let mut p = Planner::new();
        let mut labels = Vec::new();
        let mut starts = Vec::new();
        for c in 0..per_batch {
            let mut label = String::new();
            starts.push(p.mark());
            plan_case(&mut p, (c % 16) as u8, &mut rng, &corpus, &mut label);
            labels.push(label);
        }
        let c = run_c(&p.ops);
        let rs = run_rs(&p.ops);
        for (k, st) in starts.iter().enumerate() {
            let end = starts.get(k + 1).copied().unwrap_or(p.ops.len());
            compare(
                &format!("batch {b} case {k}: {}", labels[k]),
                &p.ops[*st..end],
                &c[*st..end],
                &rs[*st..end],
            );
        }
        total += per_batch;
    }
    assert_eq!(total, 2400);
}

/// Every level x strategy x windowBits (zlib wrapper) x a few memLevels on the same text: one big deflate call.
#[test]
fn full_parameter_grid_single_call() {
    let corpus = corpus();
    let data: Vec<u8> = corpus[3]
        .1
        .iter()
        .chain(corpus[5].1.iter())
        .copied()
        .take(60000)
        .collect();
    let mut ops = Vec::new();
    let mut labels = Vec::new();
    let mut slot = 0u8;
    for level in 0..=9i64 {
        for strategy in 0..=4i64 {
            for wbits in 8..=15i64 {
                for mem in [1i64, 5, 9] {
                    if wbits == 8 && false {
                        continue;
                    }
                    ops.push(Op::new(DINIT, slot, &[level, 8, wbits, mem, strategy], &[]));
                    ops.push(Op::new(DDEFL, slot, &[200000, Z_FINISH as i64], &data));
                    ops.push(Op::new(DEND, slot, &[], &[]));
                    labels.push(format!(
                        "level {level} strategy {strategy} wbits {wbits} mem {mem}"
                    ));
                    slot = (slot + 1) % 16;
                }
            }
        }
    }
    assert_eq!(labels.len(), 1200);
    for (k, chunk) in ops.chunks(3 * 100).enumerate() {
        let c = run_c(chunk);
        let rs = run_rs(chunk);
        compare(
            &format!("grid chunk {k} ({})", labels[k * 100]),
            chunk,
            &c,
            &rs,
        );
    }
}

/// raw (-9..-15) and gzip (25..31) wrappers over every level and strategy, small and large inputs.
#[test]
fn wrappers_levels_strategies() {
    let corpus = corpus();
    let mut ops = Vec::new();
    let mut slot = 0u8;
    for (_, data) in corpus.iter().take(8) {
        for wb in [-15i64, -9, 31, 25, 15] {
            for level in -1..=9i64 {
                for strategy in 0..=4i64 {
                    ops.push(Op::new(DINIT, slot, &[level, 8, wb, 8, strategy], &[]));
                    ops.push(Op::new(DDEFL, slot, &[300000, Z_FINISH as i64], data));
                    ops.push(Op::new(DEND, slot, &[], &[]));
                    slot = (slot + 1) % 16;
                }
            }
        }
    }
    for chunk in ops.chunks(3 * 200) {
        assert_same("wrappers", chunk);
    }
}

/// Flush modes at every position class: tiny buffers, sync/full/partial/block flushes between and after data.
#[test]
fn flush_modes_random_small_buffers() {
    let corpus = big_corpus();
    let mut rng = Rng(0xf1a5_0000_0000_0002);
    for batch in 0..20 {
        let mut p = Planner::new();
        let mut starts = Vec::new();
        let mut labels = Vec::new();
        for c in 0..25 {
            let slot = (c % 16) as u8;
            let (name, data) = random_input(&mut rng, &corpus);
            let data = &data[..data.len().min(20000)];
            let level = rng.below(10) as i64;
            let wb = [15i64, -15, 31, 12][rng.below(4) as usize];
            starts.push(p.mark());
            labels.push(format!(
                "{name} len {} level {level} wbits {wb}",
                data.len()
            ));
            p.push(Op::new(
                DINIT,
                slot,
                &[level, 8, wb, 1 + rng.below(9) as i64, rng.below(5) as i64],
                &[],
            ));
            let fin = rng.below(2) == 0;
            plan_deflate(&mut p, slot, data, &mut rng, FlushMix::Mixed, fin);
            p.push(Op::new(DEND, slot, &[], &[]));
        }
        let c = run_c(&p.ops);
        let rs = run_rs(&p.ops);
        for (k, st) in starts.iter().enumerate() {
            let end = starts.get(k + 1).copied().unwrap_or(p.ops.len());
            compare(
                &format!("flush batch {batch} case {k}: {}", labels[k]),
                &p.ops[*st..end],
                &c[*st..end],
                &rs[*st..end],
            );
        }
    }
}

/// deflateParams / deflateTune / deflateSetDictionary / deflateCopy / deflateReset / deflatePrime / deflatePending /
/// deflateBound / deflateGetDictionary sequences, mixed with data, on random streams.
fn gen_ops_case(p: &mut Planner, c: usize, rng: &mut Rng, corpus: &[(String, Vec<u8>)]) {
    let slot = (c % 8) as u8;
    let wb = [15i64, -15, 31, 12, 9][rng.below(5) as usize];
    let level = rng.below(10) as i64;
    p.push(Op::new(
        DINIT,
        slot,
        &[level, 8, wb, 1 + rng.below(9) as i64, rng.below(5) as i64],
        &[],
    ));
    let mut copies = Vec::new();
    for _step in 0..(3 + rng.below(8)) {
        let (_, data) = random_input(rng, corpus);
        let data = &data[..data.len().min(9000)];
        match rng.below(13) {
            0 => {
                let r = p.push(Op::new(
                    DPARAMS,
                    slot,
                    &[
                        rng.below(10) as i64 - rng.below(2) as i64,
                        rng.below(5) as i64,
                        1 + rng.below(20000) as i64,
                    ],
                    data,
                ));
                let _ = r;
            }
            1 => {
                p.push(Op::new(
                    DTUNE,
                    slot,
                    &[
                        rng.below(40) as i64,
                        rng.below(300) as i64,
                        rng.below(300) as i64,
                        rng.below(4000) as i64,
                    ],
                    &[],
                ));
            }
            2 => {
                p.push(Op::new(
                    DSETDICT,
                    slot,
                    &[],
                    &data[..data.len().min(1 + rng.below(40000) as usize)],
                ));
            }
            3 => {
                p.push(Op::new(DGETDICT, slot, &[], &[]));
            }
            4 => {
                p.push(Op::new(DPENDING, slot, &[], &[]));
            }
            5 => {
                p.push(Op::new(DBOUND, slot, &[rng.below(100000) as i64], &[]));
            }
            6 => {
                // deflatePrime writes into the pending buffer that overlays the symbol buffer (C guards
                // with pending_out, not pending); with output pending that is memory-layout dependent in
                // the C itself, so only prime when nothing is pending, as the documentation intends
                let pend = p.push(Op::new(DPENDING, slot, &[], &[]));
                if pend.extra.first() == Some(&0) {
                    p.push(Op::new(
                        DPRIME,
                        slot,
                        &[rng.below(20) as i64 - 2, rng.below(70000) as i64],
                        &[],
                    ));
                }
            }
            7 => {
                p.push(Op::new(
                    if rng.below(2) == 0 {
                        DRESET
                    } else {
                        DRESETKEEP
                    },
                    slot,
                    &[],
                    &[],
                ));
            }
            8 => {
                let dst = 8 + copies.len() as u8;
                if dst < 16 {
                    let r = p.push(Op::new(DCOPY, slot, &[dst as i64], &[]));
                    if r.ret == 0 {
                        copies.push(dst);
                    }
                }
            }
            9 => {
                if let Some(&cslot) = copies.last() {
                    // continue the copy independently of the original
                    let fin = rng.below(2) == 0;
                    plan_deflate(p, cslot, data, rng, FlushMix::Mixed, fin);
                }
            }
            _ => plan_deflate(p, slot, data, rng, FlushMix::Mixed, false),
        }
    }
    if rng.below(2) == 0 {
        plan_deflate(p, slot, &[], rng, FlushMix::Plain, true);
    }
    for cslot in copies {
        p.push(Op::new(DEND, cslot, &[], &[]));
    }
    p.push(Op::new(DEND, slot, &[], &[]));
}

#[test]
fn operation_sequences() {
    let corpus = big_corpus();
    let mut rng = Rng(0x0b5e_0000_0000_0003);
    for batch in 0..40 {
        let mut p = Planner::new();
        let mut starts = Vec::new();
        let mut labels = Vec::new();
        for c in 0..16 {
            let slot = (c % 8) as u8;
            starts.push(p.mark());
            labels.push(format!("slot {slot}"));
            gen_ops_case(&mut p, c, &mut rng, &corpus);
        }
        let c = run_c(&p.ops);
        let rs = run_rs(&p.ops);
        for (k, st) in starts.iter().enumerate() {
            let end = starts.get(k + 1).copied().unwrap_or(p.ops.len());
            compare(
                &format!("ops batch {batch} case {k}: {}", labels[k]),
                &p.ops[*st..end],
                &c[*st..end],
                &rs[*st..end],
            );
        }
    }
}

/// deflateSetHeader: gzip headers with name, comment, extra, hcrc, text flag, time, os, xflags; and misuse.
#[test]
fn gzip_headers() {
    let corpus = corpus();
    let data = &corpus[3].1[..5000];
    let mut rng = Rng(0x6a17_0000_0000_0004);
    let mut ops = Vec::new();
    let mut slot = 0u8;
    let mut bounds = vec![0usize];
    for case in 0..300 {
        if case % 20 == 0 && case > 0 {
            bounds.push(ops.len());
        }
        let level = rng.below(10) as i64 - 1;
        let wb = if case % 7 == 0 { 15 } else { 31 };
        let mut blob = Vec::new();
        blob.extend_from_slice(&(rng.below(2) as i32).to_le_bytes());
        blob.extend_from_slice(&(rng.next() & 0xffff_ffff).to_le_bytes());
        blob.extend_from_slice(&(rng.below(4) as i32).to_le_bytes());
        blob.extend_from_slice(&(rng.below(256) as i32).to_le_bytes());
        blob.extend_from_slice(&(rng.below(2) as i32).to_le_bytes());
        for _ in 0..3 {
            let present = rng.below(3) != 0;
            let n = rng.below(40) as usize;
            blob.push(present as u8);
            blob.extend_from_slice(&(n as u32).to_le_bytes());
            blob.extend((0..n).map(|_| 1 + rng.below(250) as u8));
        }
        ops.push(Op::new(
            DINIT,
            slot,
            &[level, 8, wb, 8, rng.below(5) as i64],
            &[],
        ));
        ops.push(Op::new(DSETHEADER, slot, &[], &blob));
        if case % 5 == 0 {
            ops.push(Op::new(DDEFL, slot, &[10, Z_NO_FLUSH as i64], &data[..100]));
            ops.push(Op::new(DSETHEADER, slot, &[], &blob)); // after the header went out: Z_STREAM_ERROR
        }
        ops.push(Op::new(
            DDEFL,
            slot,
            &[1 + rng.below(300) as i64, Z_SYNC_FLUSH as i64],
            &data[..2000],
        ));
        ops.push(Op::new(
            DDEFL,
            slot,
            &[100000, Z_FINISH as i64],
            &data[2000..],
        ));
        ops.push(Op::new(DEND, slot, &[], &[]));
        slot = (slot + 1) % 16;
    }
    bounds.push(ops.len());
    for w in bounds.windows(2) {
        assert_same("gzip headers", &ops[w[0]..w[1]]);
    }
}
