// Copyright 2026 The VIDI Project Authors
// SPDX-License-Identifier: Apache-2.0
// Licensed under the Apache License, Version 2.0 — see the LICENSE file
// shipped alongside this crate. You may not use this file except in
// compliance with the License.
//! vidi-scan's line-JSON parse face under a hostile RANDOM corpus.
//!
//! The boundary pin tests cover specific hand-picked bad lines; this file fuzzes
//! the same boundary with seeded-random ledgers: good rows (v0.3 chains and
//! honest v0.2 legacy rows) mixed with byte-noise, truncated faces, corrupted
//! hex, wrong-typed fields, JSON fragments and blank lines. The contract
//! under fuzz:
//!   - good rows still render (exit 0) with the EXACT unverifiable count
//!     (= the bad lines; blanks are skips, never unverifiable),
//!   - the stdout summary line carries the right supply/miners/label,
//!   - an all-bad ledger refuses typed (exit 1, "no blocks parsed (N
//!     unverifiable rows)"), non-UTF-8 bytes refuse typed,
//!   - the HTML always carries the labeled reasons and the coverage note,
//!   - and nothing panics (a panic shows as exit 101 + "panicked").
//!
//! All randomness is a seeded LCG — fully deterministic, CI-safe.

use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use tnet_core::v03::{self, BlockV03};

struct Lcg {
    s: u64,
}

impl Lcg {
    fn new(seed: u64) -> Self {
        Lcg { s: seed }
    }
    fn next(&mut self) -> u64 {
        self.s ^= self.s >> 12;
        self.s ^= self.s << 25;
        self.s ^= self.s >> 27;
        self.s.wrapping_mul(0x2545F4914F6CDD1D)
    }
    fn below(&mut self, n: u64) -> u64 {
        self.next() % n.max(1)
    }
}

fn tempdir(tag: &str) -> PathBuf {
    let d = std::env::temp_dir().join(format!(
        "vidi_scan_fuzz_{tag}_{}_{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    fs::create_dir_all(&d).unwrap();
    d
}

fn exe() -> &'static str {
    env!("CARGO_BIN_EXE_vidi-scan")
}

fn hex(b: &[u8]) -> String {
    b.iter().map(|x| format!("{x:02x}")).collect()
}

fn fixed_addr(tag: u8) -> [u8; 33] {
    let mut a = [0u8; 33];
    a[0] = 0x01;
    for b in a.iter_mut().skip(1) {
        *b = tag;
    }
    a
}

/// A canonical empty v0.3 block at height h chained to `prev` (the boundary
/// tests' recipe; scan checks the hash, not the PoW).
fn mk_block(h: u64, prev: [u8; 32], ts: u64, miner: [u8; 33]) -> BlockV03 {
    v03::assemble_block(
        &v03::AssembleParams {
            height: h,
            prev,
            ts,
            bits: 4,
            miner,
            state_root: None,
            base_fee: 0,
            fee_burned: 0,
        },
        &v03::BodyV03 {
            txs: vec![],
            seals: vec![],
            vouches: vec![],
        },
    )
    .unwrap()
}

/// The A3 line-JSON v0.3 face row: {hash, face}.
fn face_line(b: &BlockV03) -> String {
    let face = v03::encode_block_v03(b).unwrap();
    let hash = v03::block_hash_v03(b).unwrap();
    format!(
        "{{\"hash\":\"{}\",\"face\":\"{}\"}}",
        v03::hash_str(&hash),
        hex(&face)
    )
}

/// An honest flat v0.2 legacy row: the 70/30 split of the ERA emission
/// (REWARD_ATOMS — the split audit's basis for the legacy face, not the
/// flat-hold v0.3 schedule).
fn v02_row(h: u64) -> String {
    let m = tnet_core::REWARD_ATOMS / 10 * 7;
    let s = tnet_core::REWARD_ATOMS / 10 * 3;
    format!(
        r#"{{"height":{h},"ts":1794795238,"bits":4,"unit":{{"toks":[1,2,3,4]}},"miner":"aa11","coinbase_miner":{m},"coinbase_stake":{s},"gpu_verified":false}}"#
    )
}

fn run(ledger: &Path, out: &Path) -> (i32, String, String) {
    let o = Command::new(exe())
        .arg(ledger.to_str().unwrap())
        .arg("--out")
        .arg(out.to_str().unwrap())
        .output()
        .expect("spawn vidi-scan");
    (
        o.status.code().unwrap_or(-1),
        String::from_utf8_lossy(&o.stdout).into_owned(),
        String::from_utf8_lossy(&o.stderr).into_owned(),
    )
}

/// One hostile line: a mutation of a real face row or pure noise.
fn hostile_line(lcg: &mut Lcg, good: &str) -> String {
    match lcg.below(8) {
        0 => good[..(good.len() / 2)].to_string(),                       // truncation
        1 => {
            // hex corruption: overwrite one byte mid-line with "zz"
            let mut s = good.to_string();
            let pos = s.len() / 2;
            s.replace_range(pos..pos + 1, "zz");
            s
        }
        2 => format!("{{\"hash\":\"{}\",\"face\":null}}", hex(&[7u8; 32])), // wrong type
        3 => format!("{{\"height\":\"{}\"}}", lcg.below(1000)),          // wrong-typed height
        4 => "null".to_string(),                                         // JSON non-object
        5 => format!("{} bytes of noise", lcg.next()),                   // not JSON
        6 => format!("{{\"a\":{},\"b\":[1,2,3]}}", lcg.below(5)),        // irrelevant object
        _ => format!("{{\"face\":\"{}\"}}", hex(&[0u8; 4])),             // undecodable face
    }
}

fn supply_string(atoms: u128) -> String {
    let t = atoms / 1_000_000_000;
    let frac = (atoms % 1_000_000_000) / 10_000_000; // 2dp
    format!("{t}.{frac:02}")
}

/// FUZZ FACE A — v0.3 chains under a hostile random corpus: exact counts,
/// exact supply, no panics, HTML labeled. 24 seeded runs.
#[test]
fn fuzz_v03_chain_ledgers_with_random_hostility() {
    let miner = fixed_addr(0x42);
    for run_i in 0..24u64 {
        let mut lcg = Lcg::new(0x5CA3_0000 + run_i);
        let dir = tempdir("v03");
        let out = dir.join("index.html");

        let chain_len = 1 + lcg.below(9);
        let bad = 1 + lcg.below(11);
        let blanks = lcg.below(4);

        let mut prev = v03::genesis_anchor().unwrap();
        let mut good_lines = Vec::new();
        let mut supply = 0u128;
        for h in 1..=chain_len {
            let b = mk_block(h, prev, 1_794_000_000 + h * 60, miner);
            prev = v03::block_hash_v03(&b).unwrap();
            supply += v03::reward_at(h) as u128;
            good_lines.push(face_line(&b));
        }

        let mut text = String::new();
        let mut bad_lines = Vec::new();
        for _ in 0..bad {
            let pick = good_lines[lcg.below(good_lines.len() as u64) as usize].clone();
            let h = hostile_line(&mut lcg, &pick);
            bad_lines.push(h.clone());
            text.push_str(&h);
            text.push('\n');
        }
        for g in &good_lines {
            text.push_str(g);
            text.push('\n');
            if lcg.below(3) == 0 {
                text.push_str("   \n"); // blanks interleave: skips, not unverifiable
            }
        }
        for _ in 0..blanks {
            text.push('\n');
        }
        let led = dir.join("fuzz.jsonl");
        fs::write(&led, &text).unwrap();

        let (code, stdout, err) = run(&led, &out);
        assert!(!err.contains("panicked"), "run {run_i} panicked: {err}");
        assert_eq!(
            code, 0,
            "run {run_i}: good rows must render despite {bad} hostile lines (stderr: {err})"
        );
        // exact accounting: every hostile line is unverifiable, blanks are not
        let want_summary = format!(
            "written: height={chain_len} supply={} VIDI miners=1 split_violations=0 unverifiable={bad} ledger=v0.3 face ledger",
            supply_string(supply)
        );
        assert!(
            stdout.contains(&want_summary),
            "run {run_i}: summary mismatch\n  want: {want_summary}\n  got:  {stdout}"
        );
        // the HTML carries the labeled reasons and the coverage note
        let html = fs::read_to_string(&out).unwrap_or_else(|e| panic!("run {run_i}: {e}"));
        assert!(
            html.contains(&format!(
                "v0.3 heights 1..={chain_len} — 0 gaps, 0 duplicate heights, {bad} unverifiable rows excluded"
            )),
            "run {run_i}: coverage note must carry the exact unverifiable count"
        );
        assert!(html.contains("verified"), "run {run_i}: h=1 must anchor verified");
        // a truncated line and a hex-corrupted line must have labeled reasons
        assert!(
            html.contains("not JSON") || html.contains("not valid hex") || html.contains("decode_block_v03") || html.contains("neither a v0.3 face row"),
            "run {run_i}: hostile lines must carry labeled reasons in the HTML"
        );
        fs::remove_dir_all(&dir).ok();
    }
}

/// FUZZ FACE B — honest v0.2 legacy rows under the same hostility: exact
/// counts and supply, zero split violations, the legacy label, no panics.
#[test]
fn fuzz_v02_legacy_ledgers_with_random_hostility() {
    for run_i in 0..24u64 {
        let mut lcg = Lcg::new(0x5CA3_1000 + run_i);
        let dir = tempdir("v02");
        let out = dir.join("index.html");

        let n_good = 1 + lcg.below(9);
        let bad = 1 + lcg.below(11);

        let mut good_lines = Vec::new();
        let base_h = 500 + lcg.below(10_000);
        for i in 0..n_good {
            good_lines.push(v02_row(base_h + i));
        }
        let supply = tnet_core::REWARD_ATOMS as u128 * n_good as u128;

        let mut text = String::new();
        for _ in 0..bad {
            let pick = good_lines[lcg.below(good_lines.len() as u64) as usize].clone();
            text.push_str(&hostile_line(&mut lcg, &pick));
            text.push('\n');
            if lcg.below(4) == 0 {
                text.push_str("\t\n");
            }
        }
        for g in &good_lines {
            text.push_str(g);
            text.push('\n');
        }
        let led = dir.join("fuzz02.jsonl");
        fs::write(&led, &text).unwrap();

        let (code, stdout, err) = run(&led, &out);
        assert!(!err.contains("panicked"), "run {run_i} panicked: {err}");
        assert_eq!(code, 0, "run {run_i}: legacy rows must render (stderr: {err})");
        let want_summary = format!(
            "written: height={} supply={} VIDI miners=1 split_violations=0 unverifiable={bad} ledger=v0.2 legacy export",
            base_h + n_good - 1,
            supply_string(supply)
        );
        assert!(
            stdout.contains(&want_summary),
            "run {run_i}: summary mismatch\n  want: {want_summary}\n  got:  {stdout}"
        );
        let html = fs::read_to_string(&out).unwrap_or_else(|e| panic!("run {run_i}: {e}"));
        // the pure-legacy note is the exported-as-is face; the exact count
        // rides the stdout summary (asserted above)
        assert!(
            html.contains("legacy v0.2 export — rows audited as exported"),
            "run {run_i}: the legacy coverage note must render"
        );
        fs::remove_dir_all(&dir).ok();
    }
}

/// FUZZ FACE C — ledgers made of ONLY hostile input: typed loud refusal with
/// the exact unverifiable count; non-UTF-8 bytes refuse as unknown format;
/// and a good row buried in a megabyte of noise still renders.
#[test]
fn fuzz_all_hostile_refuses_loudly_and_noise_buried_good_row_renders() {
    // every line hostile, zero good rows: exit 1 with the exact count
    let mut lcg = Lcg::new(0x5CA3_2000);
    let dir = tempdir("allbad");
    let out = dir.join("index.html");
    let bad = 7 + lcg.below(20);
    let mut text = String::new();
    for _ in 0..bad {
        text.push_str(&hostile_line(&mut lcg, "{\"hash\":\"00\",\"face\":\"00\"}"));
        text.push('\n');
    }
    let led = dir.join("allbad.jsonl");
    fs::write(&led, &text).unwrap();
    let (code, _o, err) = run(&led, &out);
    assert!(!err.contains("panicked"));
    assert_eq!(code, 1, "an all-hostile ledger must refuse");
    assert!(
        err.contains(&format!("no blocks parsed ({bad} unverifiable rows)")),
        "the refusal must carry the exact unverifiable count (stderr: {err})"
    );
    assert!(!out.exists(), "no HTML may be written on a refusal");
    fs::remove_dir_all(&dir).ok();

    // non-UTF-8 bytes: typed unknown-format refusal, never a panic
    let dir = tempdir("bin");
    let out = dir.join("index.html");
    let led = dir.join("binary.jsonl");
    let mut bytes = vec![0xFFu8, 0xFE, 0x00];
    bytes.extend_from_slice(&lcg.next().to_le_bytes().repeat(64));
    fs::write(&led, &bytes).unwrap();
    let (code, _o, err) = run(&led, &out);
    assert_eq!(code, 1, "non-UTF-8 must refuse");
    assert!(
        err.contains("not UTF-8"),
        "typed unknown-format face (stderr: {err})"
    );
    fs::remove_dir_all(&dir).ok();

    // one good row buried in 20k noise lines still renders, count exact
    let dir = tempdir("buried");
    let out = dir.join("index.html");
    let b = mk_block(1, v03::genesis_anchor().unwrap(), 1_794_000_060, fixed_addr(0x42));
    let good = face_line(&b);
    let mut text = String::new();
    let noise = 20_000;
    for i in 0..noise {
        if i == noise / 2 {
            text.push_str(&good);
            text.push('\n'); // the good row rides its own line
        } else {
            text.push_str(&format!("noise line {} {}\n", lcg.next(), lcg.next()));
        }
    }
    let led = dir.join("buried.jsonl");
    fs::write(&led, &text).unwrap();
    let (code, stdout, err) = run(&led, &out);
    assert!(!err.contains("panicked"));
    assert_eq!(code, 0, "the buried good row must render (stderr: {err})");
    let reward = v03::reward_at(1) as u128;
    assert!(
        stdout.contains(&format!(
            "height=1 supply={} VIDI miners=1 split_violations=0 unverifiable={} ledger=v0.3 face ledger",
            supply_string(reward),
            noise - 1 // the good row renders; every noise line is unverifiable
        )),
        "the buried run summary must be exact: {stdout}"
    );
    fs::remove_dir_all(&dir).ok();
}
