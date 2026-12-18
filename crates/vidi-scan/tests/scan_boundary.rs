// Copyright 2026 The VIDI Project Authors
// SPDX-License-Identifier: Apache-2.0
// Licensed under the Apache License, Version 2.0 — see the LICENSE file
// shipped alongside this crate. You may not use this file except in
// compliance with the License.
//! Snapshot boundary pin tests, process level.
//!
//! The crate's unit tests (in src/main.rs) exercise parse_line/aggregate/
//! conservation directly; these tests pin the BINARY's boundary contract —
//! what a caller sees when the ledger export is hostile:
//!   1. EMPTY — an empty file, blank-line-only file, or all-garbage file
//!      refuses loudly ("no blocks parsed", exit 1); a missing file too.
//!   2. BAD LINES — garbage lines land as LABELED unverifiable rows; the
//!      snapshot still renders from the good rows (never a panic, never a
//!      silent drop), the unverifiable count rides stdout and the HTML.
//!   3. DUPLICATE HEIGHTS — a ledger with a height gap and a twice-mined
//!      height renders with the exact gaps/duplicates note (the coverage
//!      audit surfaces in the page, the run does not die).
//!   4. OVERSIZED VALUES — u64::MAX coinbases on the legacy face sum in
//!      u128, render, and count as 70/30 split violations (no wrap, no
//!      panic); honest splits stay at zero violations.
//!   5. BLANK LINES — blank/whitespace rows are skips, never unverifiable.

use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use tnet_core::v03::{self, BlockV03};

fn tempdir(tag: &str) -> PathBuf {
    let d = std::env::temp_dir().join(format!(
        "vidi_scan_boundary_{tag}_{}_{}",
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

/// A canonical empty v0.3 block at height h chained to `prev` (the unit
/// tests' recipe; scan checks the hash, not the PoW, so no grounding).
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

/// A flat v0.2 legacy row (the frozen-archive shape).
fn v02_row(h: u64, cb_m: u64, cb_s: u64) -> String {
    format!(
        r#"{{"height":{h},"ts":1794795238,"bits":4,"unit":{{"toks":[1,2,3,4]}},"miner":"aa11","coinbase_miner":{cb_m},"coinbase_stake":{cb_s},"gpu_verified":false}}"#
    )
}

/// Run the binary: ledger -> (exit code, stdout, stderr); HTML to `out`.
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

/// Run the binary with raw argv (the argv-face pins).
fn run_raw(args: &[&str]) -> (i32, String, String) {
    let o = Command::new(exe())
        .args(args)
        .output()
        .expect("spawn vidi-scan");
    (
        o.status.code().unwrap_or(-1),
        String::from_utf8_lossy(&o.stdout).into_owned(),
        String::from_utf8_lossy(&o.stderr).into_owned(),
    )
}

/// The English-only faces, process level: `--out` / `--blocks-out` write the
/// single English face each — no second face flag exists, no per-language
/// subtree is ever created, and the unknown lang flags die loudly.
#[test]
fn out_flags_write_the_english_face_only() {
    let a = v03::genesis_anchor().unwrap();
    let d = tempdir("langs");
    let ledger = d.join("blocks.jsonl");
    let b = mk_block(1, a, 1_700_000_100, fixed_addr(0x44));
    fs::write(&ledger, format!("{}\n", face_line(&b))).unwrap();

    let idx = d.join("faces");
    fs::create_dir_all(&idx).unwrap();
    let (code, _out, err) = run_raw(&[
        ledger.to_str().unwrap(),
        "--out",
        idx.join("index.html").to_str().unwrap(),
    ]);
    assert_eq!(code, 0, "index face failed: {err}");
    let html = fs::read_to_string(idx.join("index.html")).unwrap();
    assert!(
        html.contains("<html lang=\"en\">"),
        "the en face carries its lang attribute"
    );

    let (code, _out, err) = run_raw(&[
        ledger.to_str().unwrap(),
        "--blocks-out",
        idx.join("blocks.html").to_str().unwrap(),
    ]);
    assert_eq!(code, 0, "blocks face failed: {err}");
    let bhtml = fs::read_to_string(idx.join("blocks.html")).unwrap();
    assert!(
        bhtml.contains("<html lang=\"en\">"),
        "the en blocks face carries its lang attribute"
    );

    // The multi-language face flags are gone: invoking one is an unknown-flag
    // death, never a silent alias — a retired contract stays retired.
    for flag in ["--langs-out", "--blocks-langs-out"] {
        let (code, _out, err) = run_raw(&[ledger.to_str().unwrap(), flag, idx.to_str().unwrap()]);
        assert_ne!(code, 0, "{flag} must not come back");
        assert!(
            err.contains("unknown flag"),
            "{flag}: refusal names the flag, got: {err}"
        );
    }

    // No per-language subtree may exist: the language tree is retired, and a
    // directory under the faces root means a language face came back.
    for entry in fs::read_dir(&idx).unwrap() {
        let entry = entry.unwrap();
        assert!(
            !entry.file_type().unwrap().is_dir(),
            "{:?}: no directory under the faces root",
            entry.path()
        );
    }
}

// ---------------- positional slots refuse flags loudly ----------------

/// The verify-template gate: a flag-shaped token anywhere is
/// refused with scan's die family (`error: unknown flag …`, exit 1) — it
/// used to fall into the ledger slot and die later as "open --flag: …" —
/// and a second positional never silently overwrites the first.
#[test]
fn scan_positional_slots_refuse_flags_loudly() {
    // a flag-shaped token in the ledger slot, first position
    let (code, out, err) = run_raw(&["--bogus", "x.jsonl"]);
    assert_eq!(code, 1);
    assert!(out.is_empty(), "no stdout on a refusal: {out}");
    assert_eq!(err, "error: unknown flag --bogus\n");

    // a flag-shaped token after a known flag: same gate (the gate does not
    // depend on position)
    let (code, _, err) = run_raw(&["--out", "o.html", "--json"]);
    assert_eq!(code, 1);
    assert_eq!(err, "error: unknown flag --json\n");

    // two positional ledgers: the multiple-paths gate (verify's template
    // wording), fired before any file is read
    let (code, _, err) = run_raw(&["a.jsonl", "b.jsonl"]);
    assert_eq!(code, 1);
    assert_eq!(err, "error: multiple ledger paths given\n");

    println!("==== REPORT [scan-argv-gates] unknown-flag x2 + multiple-paths, exit 1 verbatim ====");
}

fn assert_stdout_shape(stdout: &str, height: &str, supply: &str, miners: &str, splits: &str, unver: &str, ledger: &str) {
    let want = format!(
        "written: height={height} supply={supply} VIDI miners={miners} split_violations={splits} unverifiable={unver} ledger={ledger}"
    );
    assert!(
        stdout.contains(&want),
        "stdout summary mismatch\n  want substring: {want}\n  stdout: {stdout}"
    );
}

/// FACE 1 — empty / blank / all-garbage / missing ledgers refuse loudly.
#[test]
fn empty_and_hostile_ledgers_refuse_loudly() {
    let dir = tempdir("empty");
    let out = dir.join("index.html");

    // the empty file
    let led = dir.join("empty.jsonl");
    fs::write(&led, b"").unwrap();
    let (code, _, err) = run(&led, &out);
    assert_eq!(code, 1, "an empty ledger must exit 1");
    assert!(
        err.contains("no blocks parsed (0 unverifiable rows)"),
        "typed refusal (stderr: {err})"
    );

    // blank lines only (skips, still zero rows)
    let led = dir.join("blank.jsonl");
    fs::write(&led, "\n\n   \n\t\n").unwrap();
    let (code, _, err) = run(&led, &out);
    assert_eq!(code, 1, "a blank-only ledger must exit 1");
    assert!(
        err.contains("no blocks parsed (0 unverifiable rows)"),
        "typed refusal (stderr: {err})"
    );

    // all-garbage: every line lands as an unverifiable row, still no blocks
    let led = dir.join("garbage.jsonl");
    fs::write(&led, "not json\n{\"a\":1}\n{\"face\":\"zz\"}\n").unwrap();
    let (code, _, err) = run(&led, &out);
    assert_eq!(code, 1, "an all-garbage ledger must exit 1");
    assert!(
        err.contains("no blocks parsed (3 unverifiable rows)"),
        "the unverifiable count must be carried to the refusal (stderr: {err})"
    );

    // missing file
    let (code, _, err) = run(&dir.join("nope.jsonl"), &out);
    assert_eq!(code, 1, "a missing ledger must exit 1");
    assert!(err.contains("open"), "typed open error (stderr: {err})");
    assert!(!out.exists(), "no HTML may be written on a refusal");
    fs::remove_dir_all(&dir).ok();
}

/// FACE 2 — garbage lines are labeled unverifiable; good rows still render.
#[test]
fn bad_lines_are_labeled_not_fatal() {
    let dir = tempdir("bad");
    let led = dir.join("mixed.jsonl");
    let out = dir.join("index.html");
    let mut text = String::new();
    text.push_str("{\"face\":\"zznot-hex\"}\n"); // bad hex face
    text.push_str("totally not json\n"); // not JSON
    let miner = fixed_addr(0x42);
    let mut prev = v03::genesis_anchor().unwrap();
    for h in 1..=3u64 {
        let b = mk_block(h, prev, 1_794_000_000 + h * 60, miner);
        prev = v03::block_hash_v03(&b).unwrap();
        text.push_str(&face_line(&b));
        text.push('\n');
    }
    text.push_str("{\"height\":\"seven\"}\n"); // no u64 height, no face
    text.push_str("   \n"); // a blank skip among the garbage
    fs::write(&led, &text).unwrap();

    let (code, stdout, err) = run(&led, &out);
    assert_eq!(code, 0, "good rows must render despite garbage (stderr: {err})");
    let supply: u128 = (1..=3u64)
        .map(|h| v03::reward_at(h) as u128)
        .sum();
    let t = supply / 1_000_000_000;
    let frac = (supply % 1_000_000_000) / 10_000_000;
    assert_stdout_shape(
        &stdout,
        "3",
        &format!("{t}.{frac:02}"),
        "1",
        "0",
        "3",
        "v0.3 face ledger",
    );

    // the page carries the labeled reasons and the coverage note
    let html = fs::read_to_string(&out).unwrap();
    assert!(html.contains("face is not valid hex"), "bad-hex reason rendered");
    assert!(html.contains("not JSON"), "not-json reason rendered");
    assert!(
        html.contains("neither a v0.3 face row nor a flat v0.2 block row"),
        "wrong-shape reason rendered"
    );
    assert!(
        html.contains("v0.3 heights 1..=3 — 0 gaps, 0 duplicate heights, 3 unverifiable rows excluded"),
        "the coverage note must carry the unverifiable count"
    );
    assert!(html.contains("verified"), "h=1 anchors to the real genesis anchor");
    fs::remove_dir_all(&dir).ok();
}

/// FACE 3 — a height gap plus a twice-mined height render, never die.
#[test]
fn gap_and_duplicate_heights_render_with_the_note() {
    let dir = tempdir("dup");
    let led = dir.join("dup.jsonl");
    let out = dir.join("index.html");
    let miner = fixed_addr(0x42);
    let mut prev = v03::genesis_anchor().unwrap();
    let b1 = mk_block(1, prev, 1_794_000_060, miner);
    prev = v03::block_hash_v03(&b1).unwrap();
    let b3a = mk_block(3, prev, 1_794_000_180, miner);
    let b3b = mk_block(3, prev, 1_794_000_240, miner); // same height, other ts
    let mut text = String::new();
    text.push_str(&face_line(&b1));
    text.push('\n');
    text.push_str(&face_line(&b3a));
    text.push('\n');
    text.push_str(&face_line(&b3b));
    text.push('\n');
    fs::write(&led, text).unwrap();

    let (code, stdout, err) = run(&led, &out);
    assert_eq!(code, 0, "dup/gap ledger must render (stderr: {err})");
    let supply = v03::reward_at(1) as u128 + 2 * v03::reward_at(3) as u128;
    let t = supply / 1_000_000_000;
    let frac = (supply % 1_000_000_000) / 10_000_000;
    assert_stdout_shape(&stdout, "3", &format!("{t}.{frac:02}"), "1", "0", "0", "v0.3 face ledger");
    let html = fs::read_to_string(&out).unwrap();
    assert!(
        html.contains("v0.3 heights 1..=3 — 1 gaps, 1 duplicate heights, 0 unverifiable rows excluded"),
        "the gaps/duplicates note must be exact (html fragment missing)"
    );
    fs::remove_dir_all(&dir).ok();
}

/// FACE 4 — oversized legacy coinbases: u128 sums, split violations counted.
#[test]
fn oversized_v02_values_render_and_flag() {
    let dir = tempdir("big");
    let out = dir.join("index.html");

    // honest 70/30 splits over three legacy rows: zero violations
    let led = dir.join("honest.jsonl");
    let honest = (1..=3u64)
        .map(|h| v02_row(h, 350_000_000_000, 150_000_000_000))
        .collect::<Vec<_>>()
        .join("\n");
    fs::write(&led, honest + "\n").unwrap();
    let (code, stdout, err) = run(&led, &out);
    assert_eq!(code, 0, "honest legacy ledger must render (stderr: {err})");
    assert_stdout_shape(&stdout, "3", "1500.00", "1", "0", "0", "v0.2 legacy export");
    let html = fs::read_to_string(&out).unwrap();
    assert!(
        html.contains("legacy v0.2 export — rows audited as exported"),
        "the legacy coverage note must be exact"
    );

    // oversized: u64::MAX on both coinbase legs of every row
    let led = dir.join("huge.jsonl");
    let huge = (1..=3u64)
        .map(|h| v02_row(h, u64::MAX, u64::MAX))
        .collect::<Vec<_>>()
        .join("\n");
    fs::write(&led, huge + "\n").unwrap();
    let (code, stdout, err) = run(&led, &out);
    assert_eq!(code, 0, "oversized values must not kill the render (stderr: {err})");
    // the u128 sum rendered exactly (no wrap, no panic): 3 rows x 2 legs x u64::MAX
    let supply = 3u128 * 2 * (u64::MAX as u128);
    let t = supply / 1_000_000_000;
    let frac = (supply % 1_000_000_000) / 10_000_000;
    assert_stdout_shape(&stdout, "3", &format!("{t}.{frac:02}"), "1", "3", "0", "v0.2 legacy export");
    fs::remove_dir_all(&dir).ok();
}

/// FACE 5 — blank/whitespace lines are skips: they never inflate the
/// unverifiable count and never break the parse.
#[test]
fn blank_lines_are_skips_not_unverifiable() {
    let dir = tempdir("blank");
    let led = dir.join("spaced.jsonl");
    let out = dir.join("index.html");
    let miner = fixed_addr(0x42);
    let mut prev = v03::genesis_anchor().unwrap();
    let mut text = String::from("\n   \n\t\n");
    for h in 1..=2u64 {
        let b = mk_block(h, prev, 1_794_000_000 + h * 60, miner);
        prev = v03::block_hash_v03(&b).unwrap();
        text.push_str(&face_line(&b));
        text.push_str("\n\n");
    }
    fs::write(&led, text).unwrap();
    let (code, stdout, err) = run(&led, &out);
    assert_eq!(code, 0, "blank-padded ledger must render (stderr: {err})");
    let supply = v03::reward_at(1) as u128 + v03::reward_at(2) as u128;
    let t = supply / 1_000_000_000;
    let frac = (supply % 1_000_000_000) / 10_000_000;
    assert_stdout_shape(&stdout, "2", &format!("{t}.{frac:02}"), "1", "0", "0", "v0.3 face ledger");
    fs::remove_dir_all(&dir).ok();
}
