//! vidi-scan — static zero-JS block-explorer snapshot for the VIDI mainnet.
//!
//!   vidi-scan <ledger> [--out <index.html>] [--blocks-out <blocks.html>]
//!                     [--pool-stats <stats.json>]
//!   vidi-scan <ledger> --langs-out <dir>          # index face (English)
//!   vidi-scan <rows>   --blocks-langs-out <dir>   # blocks face (English)
//!
//! The site is English-only: `--langs-out` writes the single
//! `<dir>/index.html` face and `--blocks-langs-out` writes the single
//! `<dir>/blocks.html` face — no per-language subtrees, no language bar.
//! The flag names stay because the deployment's strip cycle calls them.
//! English is canonical (`src/i18n.json`); the dictionary is validated at
//! startup — a missing key aborts the render.
//!
//! Reads a chain ledger export (one JSON row per line) and renders a
//! self-contained HTML page — no JavaScript, no external assets:
//!
//! - headline stats: height, minted supply, miner count, GPU-verified share
//! - **fair-launch audit**: per-block coinbase split checked against the
//!   protocol constants (70% miners / 30% stake / 0% developers — a
//!   permanent red line), violations counted (expected: 0)
//! - **emission conservation (v0.3, coinbase face)**: the per-height emission
//!   `coinbase_for(h)` is replayed into the native `StateV03` escrow
//!   projection and the conservation identity is checked fail-closed.
//!   Full-body rows (VLDG records, face rows) hand the gated settlement the
//!   block's real duty face (parent hash + the block's vouch entries — at a
//!   window-batched height the duty set resolves through a replay-local
//!   claim table rebuilt from the stream, exactly as the node commits it)
//!   and the identity counts the stake gate's burns; body-less rows (flat
//!   exports, head-only records) are refused at gated heights.
//!   Scope note (fees active): this face audits the EMISSION
//!   schedule — the replay intentionally excludes transaction bodies, so
//!   the fee burn does not enter it. The exact circulating-supply
//!   decomposition (minted minus burned fees, escrow outstanding/burned,
//!   slashing burn, pool) is vidi-verify's supply identity — the per-tx
//!   fee surface is audited there, not here.
//! - difficulty history with the work/target figure (v0.3: `1 << bits`,
//!   all-v2 rule from genesis; the v0.2 legacy export keeps its v1/v2 labels)
//! - miner roster and recent blocks
//! - optional pool face (`--pool-stats`: the pool's own stats reply captured
//!   to a file, rendered as-is and labeled self-reported — scan stays
//!   offline, the caller captures the file)
//!
//! Dual-read ledger dispatch (shared A4 contract): a row carrying a `face`
//! field is hex-decoded; if the decoded bytes start with `{` the payload is a
//! legacy v0.2 block JSON, otherwise it goes through the v0.3 binary decoder
//! `tnet_core::v03::decode_block_v03` (block hash only via `block_hash_v03`,
//! addresses displayed only via `addr_str` — ADDR_LEN 33). A flat v0.2 row
//! (no `face`, legacy blocks.jsonl shape) takes the preserved legacy path so
//! frozen v0.2 archives keep rendering. No other magic bytes are used.
//!
//! The page only contains measured on-chain facts (project red line:
//! measured numbers only). Testnet tokens have no value.

// Copyright 2026 The VIDI Project Authors
// SPDX-License-Identifier: Apache-2.0
// Licensed under the Apache License, Version 2.0 — see the LICENSE file
// shipped alongside this crate. You may not use this file except in
// compliance with the License.
mod i18n;

use serde_json::Value;
use std::collections::BTreeMap;
use std::fs;
use tnet_core::gov::gov_active_at;
use tnet_core::state_v03::{state_root_v03, BlockDuty, StateV03};
use tnet_core::tx::hex_to_bytes;
use tnet_core::v03::{self, BlockV03, VouchClaimRecordV03, VouchClaimTableV03};
use tnet_core::{RETARGET2_HEIGHT, REWARD_ATOMS};

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let mut ledger_path: Option<String> = None;
    // Small fix (2026-12-07): the index face used to default-write to
    // cwd's "index.html" even when the caller asked for ONLY --blocks-out —
    // a side-write that landed "index.html" in whatever cwd the invocation
    // had (observed in deployment as a Permission-denied error after a successful
    // --blocks-out run). Explicit --out still always writes; the default
    // "index.html" applies only when no face flag was given at all.
    let mut out: Option<String> = None;
    let mut pool_stats_path: Option<String> = None;
    let mut blocks_out: Option<String> = None;
    // English-only faces: one directory carrying index.html and blocks.html
    // at the root, both rendered from one ledger parse. The flag names keep
    // the deployment's calling contract; the per-language subtrees are gone.
    let mut langs_out: Option<String> = None;
    let mut blocks_langs_out: Option<String> = None;
    let mut it = args.iter();
    while let Some(a) = it.next() {
        match a.as_str() {
            "--out" => {
                out = Some(
                    it.next()
                        .cloned()
                        .unwrap_or_else(|| die("missing value for --out")),
                )
            }
            "--langs-out" => {
                langs_out = Some(
                    it.next()
                        .cloned()
                        .unwrap_or_else(|| die("missing value for --langs-out")),
                )
            }
            "--blocks-langs-out" => {
                blocks_langs_out = Some(
                    it.next()
                        .cloned()
                        .unwrap_or_else(|| die("missing value for --blocks-langs-out")),
                )
            }
            "--pool-stats" => {
                pool_stats_path = Some(
                    it.next()
                        .cloned()
                        .unwrap_or_else(|| die("missing value for --pool-stats")),
                )
            }
            "--blocks-out" => {
                blocks_out = Some(
                    it.next()
                        .cloned()
                        .unwrap_or_else(|| die("missing value for --blocks-out")),
                )
            }
            // The verify-template gate: a flag-shaped token is
            // refused loudly, never swallowed into the ledger slot (where it
            // used to die later as "open --flag: …").
            _ if a.starts_with("--") => die(&format!("unknown flag {a}")),
            _ => {
                if ledger_path.is_some() {
                    die("multiple ledger paths given");
                }
                ledger_path = Some(a.clone());
            }
        }
    }
    let ledger_path = ledger_path.unwrap_or_else(|| {
        die("usage: vidi-scan <ledger.vldg|ledger.jsonl> [--out index.html] [--blocks-out blocks.html] [--langs-out dir] [--blocks-langs-out dir] [--pool-stats pool-stats.json]")
    });

    let anchor = v03::genesis_anchor().unwrap_or_else(|e| die(&format!("genesis anchor: {e}")));

    let raw =
        fs::read(&ledger_path).unwrap_or_else(|e| die(&format!("open {}: {e}", ledger_path)));
    let mut rows: Vec<Row> = Vec::new();
    let mut unver: Vec<Unverifiable> = Vec::new();
    // Whole-file format dispatch, same as vidi-index /
    // vidi-verify: a file starting with the VLDG record magic is the node's
    // binary ledger; anything else must be UTF-8 line-JSON, and the v0.3 face
    // lines plus the v0.2 legacy rows replay per line exactly as before
    // (frozen archives stay verifiable forever).
    let mut export_text: Option<String> = None;
    let container = if raw.starts_with(&tnet_core::ledger_vldg::LEDGER_MAGIC) {
        walk_vldg(&raw, &mut rows, &mut unver, &anchor)
            .unwrap_or_else(|e| die(&e));
        Container::Vldg
    } else {
        let text = match String::from_utf8(raw) {
            Ok(t) => t,
            Err(_) => die(&format!(
                "{ledger_path}: not a VLDG binary ledger and not UTF-8 text — unknown ledger format"
            )),
        };
        // The --blocks-out face re-reads these same export rows
        // for the per-block explorer fields (prev/seals/tx counts) the
        // scan Row model does not carry. A megabyte-scale clone of a
        // one-shot tool's input is the honest price of not entangling the
        // two parsers.
        if blocks_out.is_some() || blocks_langs_out.is_some() {
            export_text = Some(text.clone());
        }
        for (i, line) in text.lines().enumerate() {
            match parse_line(line, i + 1, &anchor) {
                Parsed::Row(r) => rows.push(r),
                Parsed::Unverifiable(u) => unver.push(u),
                Parsed::Skip => {}
            }
        }
        Container::Jsonl
    };
    if rows.is_empty() {
        die(&format!(
            "no blocks parsed ({} unverifiable rows) — is this a chain ledger export?",
            unver.len()
        ));
    }
    // Fail-closed EMISSION conservation for the v0.3 face (coinbase scope —
    // the replay excludes tx bodies, so the fee burn does not enter it;
    // circulating supply = minted − fee_burned_total, audited by vidi-verify):
    // any escrow identity or emission-schedule divergence aborts the snapshot
    // loudly (contract: an Err from escrow_conservation_v03 must never be
    // swallowed).
    if let Err(e) = v03_conservation(&rows) {
        die(&format!("v0.3 emission conservation: {e}"));
    }
    let mut stats = aggregate(&rows);
    stats.container = container;
    let pool = load_pool_stats(pool_stats_path.as_deref());
    for lang in i18n::LANGS {
        i18n::validate(lang).unwrap_or_else(|e| die(&e));
    }
    let html = render(&stats, &rows, &unver, &anchor, pool.as_ref(), "en");
    // Small fix: write the index face when explicitly requested, or
    // when no face flag was given (legacy default). With only --blocks-out,
    // the caller asked for the blocks face alone — no cwd side-write.
    let out_path = out.clone().or_else(|| {
        if blocks_out.is_none() && langs_out.is_none() && blocks_langs_out.is_none() {
            Some("index.html".to_string())
        } else {
            None
        }
    });
    if let Some(out_path) = &out_path {
        fs::write(out_path, html).unwrap_or_else(|e| die(&format!("write {out_path}: {e}")));
        println!(
            "{} written: height={} supply={} VIDI miners={} split_violations={} unverifiable={} ledger={}",
            out_path,
            stats.height_max,
            format_atoms(stats.supply_m + stats.supply_s),
            stats.miners.len(),
            stats.split_violations,
            unver.len(),
            stats.container_label(),
        );
    }
    // The English-only index face: one file at the directory root — no
    // per-language subtree is ever created.
    if let Some(dir) = &langs_out {
        fs::create_dir_all(dir).unwrap_or_else(|e| die(&format!("mkdir {dir}: {e}")));
        let dst = format!("{dir}/index.html");
        let page = render(&stats, &rows, &unver, &anchor, pool.as_ref(), "en");
        fs::write(&dst, page).unwrap_or_else(|e| die(&format!("write {dst}: {e}")));
        println!(
            "langs index written: dir={} langs={} height={}",
            dir,
            i18n::LANGS.len(),
            stats.height_max,
        );
    }
    // The block-explorer face — latest 64 blocks with full
    // header fields, one zero-JS <details> disclosure per block.
    if blocks_out.is_some() || blocks_langs_out.is_some() {
        let text = export_text.clone().unwrap_or_else(|| {
            die("the --blocks-out face needs the export-row jsonl (vidi-index export-vldg output), not the raw VLDG ledger — the explorer fields (prev / seals / tx counts) ride the export rows")
        });
        if let Some(bp) = &blocks_out {
            let html = render_blocks(&text, &stats, "en");
            fs::write(bp, html).unwrap_or_else(|e| die(&format!("write {}: {e}", bp)));
            println!(
                "{} written: tip={} blocks_shown=64 face=zero-js",
                bp, stats.height_max,
            );
        }
        // The English-only blocks face: one file at the directory root.
        if let Some(dir) = &blocks_langs_out {
            fs::create_dir_all(dir).unwrap_or_else(|e| die(&format!("mkdir {dir}: {e}")));
            let dst = format!("{dir}/blocks.html");
            let page = render_blocks(&text, &stats, "en");
            fs::write(&dst, page).unwrap_or_else(|e| die(&format!("write {dst}: {e}")));
            println!(
                "langs blocks written: dir={} langs={} tip={}",
                dir,
                i18n::LANGS.len(),
                stats.height_max,
            );
        }
    }
}

fn die(msg: &str) -> ! {
    eprintln!("error: {msg}");
    std::process::exit(1);
}

// ---------------- ledger row model (dual-read) ----------------

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Ver {
    V02,
    V03,
}

#[derive(Clone, Debug)]
struct Row {
    ver: Ver,
    height: u64,
    ts: u64,
    bits: u32,
    /// Display form: v0.3 = `addr_str` (33B address), v0.2 = export's miner field.
    miner: String,
    /// v0.3 binary identity for the conservation replay; None on the v0.2 path.
    miner_addr: Option<[u8; 33]>,
    toks: Vec<i64>,
    cb_m: u64,
    cb_s: u64,
    /// GPU-acceptance bit. Two generations, one column: v0.2 rows carry the
    /// export's `gpu_verified` field; v0.3 rows carry the VLDG record flags
    /// bit0 (decided in the 2026-11-28 review — the earlier "feed source
    /// UNDECIDED" stance is lifted). Pure passthrough in both
    /// generations: scan adds no interpretation beyond the bit's value.
    gpu_verified: bool,
    /// v0.3: `block_hash_v03` display hex (cross-checked against the row's own
    /// `hash` field); v0.2: empty (hash not re-derived on the legacy path).
    block_hash: String,
    /// v0.3 height-1 rows: header.prev == genesis anchor. None elsewhere.
    anchor_ok: Option<bool>,
    /// v0.3 rows at ACTIVATED heights carry the DISPLAY face —
    /// Some(vouches_count > 0): "vouched" / "unvouched". None elsewhere
    /// (pre-activation heights and the v0.2 legacy path). scan has NO
    /// registry and verifies NO signatures: this column is the carried
    /// COUNT, the verification face is vidi-verify / vidi-index.
    vouched: Option<bool>,
    /// v0.3 rows at ACTIVATED heights carry the per-block count of
    /// GOV-kind txs (kinds 4/5/6). None at unactivated heights and on the
    /// v0.2 legacy path. Same observation-face discipline as `vouched`:
    /// scan verifies NO governance semantics — the acceptance authority is
    /// the node's state machine (replayed by vidi-verify / vidi-index).
    gov: Option<u32>,
    /// v0.3 duty face for the gated conservation replay: the header's
    /// parent hash (the duty roster's draw seed). None on the v0.2 legacy
    /// path (excluded from the replay) and when a flat row's `prev` is not
    /// valid 32-byte hex.
    prev_hash: Option<[u8; 32]>,
    /// v0.3 duty face: the block body's carried vouch entries (duty
    /// credit). None means the row carries NO BODY (flat export rows,
    /// head-only records) — not the same as an empty entry set, which a
    /// full-body row at an activated height legitimately carries when no
    /// vouches were included. scan verifies NO signatures: the entries ride
    /// the ledger exactly as the node accepted them, in the LIGHT form (the
    /// 4.6KB ML-DSA signature never rides a row — the fields below are the
    /// claim-table and duty-resolver inputs).
    vouch_entries: Option<Vec<RowVouchEntry>>,
    /// v0.3 seal face: the block body's carried sealing verdicts, verbatim
    /// as the node accepted them (scan verifies no signatures itself — the
    /// replay validator re-checks the distinct-key quorum at/after the
    /// verify pin and replays the h+1 verifier-pay settlement from them).
    /// None = the row carries no body, same convention as `vouch_entries`.
    seal_votes: Option<Vec<v03::SealVoteV03>>,
}

/// One vouch entry as the scan replay sees it — the dual-form face of the
/// window-batch redesign, stripped to exactly what the claim-table rebuild
/// and the duty resolver read. `Full` keeps the fields the claim digest
/// binds (a first sighting installs its record from them); `Ref` is the
/// 97-byte window reference verbatim (signer, anchor hash, claim digest).
/// The acceptance authority is the node (replayed with full verification by
/// vidi-index / vidi-verify): scan resolves the DUTY SET only.
#[derive(Clone, Debug, PartialEq, Eq)]
enum RowVouchEntry {
    Full {
        signer: [u8; 33],
        /// the claim's anchor block hash (the FULL face's `block_hash`)
        anchor_hash: [u8; 32],
        work_nonce: [u8; 32],
        work_logits: [u8; 32],
    },
    /// a reference entry rides a body verbatim once the dual-form body is
    /// live (batch-active decode admits it); batch replay tests also
    /// construct it directly.
    Ref {
        signer: [u8; 33],
        anchor_hash: [u8; 32],
        claim_digest: [u8; 32],
    },
}

impl RowVouchEntry {
    fn signer(&self) -> &[u8; 33] {
        match self {
            RowVouchEntry::Full { signer, .. } | RowVouchEntry::Ref { signer, .. } => signer,
        }
    }
}

#[derive(Debug)]
struct Unverifiable {
    line_no: usize,
    height: Option<u64>,
    /// Source version annotation (contract: unverifiable rows are labeled with
    /// the ledger version they came from).
    ver: &'static str,
    reason: String,
}

enum Parsed {
    Row(Row),
    Unverifiable(Unverifiable),
    Skip,
}

fn unv(line_no: usize, height: Option<u64>, ver: &'static str, reason: String) -> Parsed {
    Parsed::Unverifiable(Unverifiable {
        line_no,
        height,
        ver,
        reason,
    })
}

/// One ledger line -> row / unverifiable record / blank-line skip.
fn parse_line(line: &str, line_no: usize, anchor: &[u8; 32]) -> Parsed {
    let t = line.trim();
    if t.is_empty() {
        return Parsed::Skip;
    }
    let v: Value = match serde_json::from_str(t) {
        Ok(v) => v,
        Err(e) => return unv(line_no, None, "unknown", format!("not JSON: {e}")),
    };
    if let Some(face) = v["face"].as_str() {
        return parse_face_row(face, v["hash"].as_str(), line_no, anchor);
    }
    // Flat v0.3 row (vidi-index export-vldg): the block already decoded
    // at export time through the same-source tnet-core codec — flat fields,
    // `hash` = the exporter's block_hash_v03 recompute, no body. The gov
    // display face is honestly absent here (tx kinds are not in the flat row).
    if v["fee_burned"].is_u64() && v["unit"].is_object() && v["height"].is_u64() {
        return parse_v03_flat_row(&v, line_no, anchor);
    }
    if v["height"].is_u64() {
        // preserved legacy path: flat v0.2 blocks.jsonl row (frozen archives)
        return parse_v02_row(&v, line_no);
    }
    unv(
        line_no,
        None,
        "unknown",
        "neither a v0.3 face row nor a flat v0.2 block row".into(),
    )
}

/// Sanctioned dual-read discriminator (shared contract #2): after decoding the
/// face bytes, a leading `{` marks an embedded legacy v0.2 block JSON payload;
/// anything else is the v0.3 binary wire (varint(header_len) || header ||
/// body_id(32) || varint(body_len) || body) and goes through
/// `decode_block_v03`. No other magic bytes.
fn parse_face_row(
    face: &str,
    hash_field: Option<&str>,
    line_no: usize,
    anchor: &[u8; 32],
) -> Parsed {
    let bytes = match hex_to_bytes(face) {
        Ok(b) => b,
        Err(e) => return unv(line_no, None, "v0.3", format!("face is not valid hex: {e}")),
    };
    if bytes.is_empty() {
        return unv(line_no, None, "v0.3", "empty face".into());
    }
    if bytes[0] == b'{' {
        // legacy v0.2 block JSON embedded in the face slot
        return match serde_json::from_slice::<Value>(&bytes) {
            Ok(v) => parse_v02_row(&v, line_no),
            Err(e) => unv(
                line_no,
                None,
                "v0.2",
                format!("face JSON blob does not parse: {e}"),
            ),
        };
    }
    let b: BlockV03 = match v03::decode_block_v03(&bytes) {
        Ok(b) => b,
        Err(e) => return unv(line_no, None, "v0.3", format!("decode_block_v03: {e}")),
    };
    // A line-JSON v0.3 face carries no container-level GPU bit (only the
    // VLDG record does), so the JSONL path passes false — honest absence,
    // not an invented value.
    v03_row_checks(b, hash_field, line_no, anchor, false)
}

/// Post-decode v0.3 checks, then map the header onto a display row.
fn v03_row_checks(
    b: BlockV03,
    hash_field: Option<&str>,
    line_no: usize,
    anchor: &[u8; 32],
    gpu: bool,
) -> Parsed {
    let h = &b.header;
    // Fees/vouches are fail-closed to zero until the Forks table activates them.
    // Never panic: flag the block unverifiable, labeled with its source version.
    if !v03::FEES_ACTIVE
        && (h.base_fee != 0 || h.fee_burned != 0 || b.body.txs.iter().any(|t| t.fee != 0))
    {
        return unv(
            line_no,
            Some(h.height),
            "v0.3",
            "nonzero fee surface while fees are inactive (fail-closed)".into(),
        );
    }
    if !v03::vouches_active_at(h.height) && !b.body.vouches.is_empty() {
        return unv(
            line_no,
            Some(h.height),
            "v0.3",
            "nonempty vouches while vouches are inactive (fail-closed)".into(),
        );
    }
    // Block hash ONLY via block_hash_v03 (= sha256(header)); cross-check the
    // row's own hash field when the ledger carries one.
    let hash = match v03::block_hash_v03(&b) {
        Ok(x) => x,
        Err(e) => {
            return unv(
                line_no,
                Some(h.height),
                "v0.3",
                format!("block_hash_v03: {e}"),
            )
        }
    };
    if let Some(hf) = hash_field {
        if hf != v03::hash_str(&hash) {
            return unv(
                line_no,
                Some(h.height),
                "v0.3",
                "ledger hash field != block_hash_v03 (stale or tampered row)".into(),
            );
        }
    }
    // Genesis-row red lines (when the export carries the h=0 header): prev must
    // be zeros and the embedded empty-state root must match the native default.
    if h.height == 0 {
        if h.prev != [0u8; 32] {
            return unv(
                line_no,
                Some(0),
                "v0.3",
                "genesis row prev is not zeros".into(),
            );
        }
        let want = state_root_v03(&StateV03::default());
        if h.state_root != Some(want) {
            return unv(
                line_no,
                Some(0),
                "v0.3",
                "genesis state_root mismatch".into(),
            );
        }
        if v03::hash_str(&hash) != v03::hash_str(anchor) {
            return unv(
                line_no,
                Some(0),
                "v0.3",
                "genesis row hash != genesis anchor".into(),
            );
        }
    }
    // Zero-premine anchor check: block 1 must chain to the genesis header hash.
    let anchor_ok = if h.height == 1 {
        Some(h.prev == *anchor)
    } else {
        None
    };
    let (cb_m, cb_s) = v03::coinbase_for(h.height);
    // The display face rides the header count — nothing is verified
    // here (no registry on this face); at unactivated heights it is honestly
    // absent
    let vouched = if v03::vouches_active_at(h.height) {
        Some(h.vouches_count > 0)
    } else {
        None
    };
    // The gov DISPLAY face — per-block count of GOV-kind txs at
    // activated heights, honestly absent otherwise. Observation only: scan
    // holds no governance semantics, the node's state machine decides.
    let gov = if gov_active_at(h.height) {
        Some(
            b.body
                .txs
                .iter()
                .filter(|t| {
                    (v03::TX_KIND_GOV_PROPOSE..=v03::TX_KIND_GOV_CHALLENGE).contains(&t.kind)
                })
                .count() as u32,
        )
    } else {
        None
    };
    Parsed::Row(Row {
        ver: Ver::V03,
        height: h.height,
        ts: h.ts,
        bits: h.bits as u32,
        miner: v03::addr_str(&h.miner),
        miner_addr: Some(h.miner),
        toks: h.unit.toks.clone(),
        cb_m,
        cb_s,
        gpu_verified: gpu, // v0.3 feed = VLDG flags bit0 (decided in the 2026-11-28 review)
        block_hash: v03::hash_str(&hash),
        anchor_ok,
        vouched,
        gov,
        prev_hash: Some(h.prev),
        // the body's carried entries verbatim (Full claims keep their
        // digest-bound fields, the 4.6KB sig is dropped — scan never
        // verifies it; Refs ride as decoded)
        vouch_entries: Some(
            b.body
                .vouches
                .iter()
                .map(|e| match e {
                    v03::VouchEntryV03::Full(v) => RowVouchEntry::Full {
                        signer: v.signer,
                        anchor_hash: v.block_hash,
                        work_nonce: v.work_nonce,
                        work_logits: v.work_logits,
                    },
                    v03::VouchEntryV03::Ref(r) => RowVouchEntry::Ref {
                        signer: r.signer,
                        anchor_hash: r.anchor_hash,
                        claim_digest: r.claim_digest,
                    },
                })
                .collect(),
        ),
        // the body's carried seal verdicts verbatim — the replay validator
        // re-checks the distinct-key quorum at/after the verify pin and
        // replays the h+1 verifier-pay settlement from them (scan itself
        // verifies no signatures; the node accepted this face)
        seal_votes: Some(b.body.seal_votes.clone()),
    })
}

/// Flat v0.3 row (vidi-index `export-vldg`): all display/audit fields
/// arrive decoded; the split audit still runs against the per-height emission
/// schedule on the EXPORTED coinbase pair (non-tautological w.r.t. the
/// exporter), the roster and GPU passthrough behave exactly as on face rows,
/// and the h=1 genesis-anchor check re-derives from the row's own `prev`.
fn parse_v03_flat_row(v: &Value, line_no: usize, anchor: &[u8; 32]) -> Parsed {
    let missing = |f: &str| {
        unv(
            line_no,
            v["height"].as_u64(),
            "v0.3",
            format!("flat row missing field {f}"),
        )
    };
    let height = match v["height"].as_u64() {
        Some(x) => x,
        None => return missing("height"),
    };
    let cb_m = match v["coinbase_miner"].as_u64() {
        Some(x) => x,
        None => return missing("coinbase_miner"),
    };
    let cb_s = match v["coinbase_stake"].as_u64() {
        Some(x) => x,
        None => return missing("coinbase_stake"),
    };
    let miner_hex = v["miner"].as_str().unwrap_or("");
    let miner_b = match hex_to_bytes(miner_hex) {
        Ok(b) if b.len() == 33 => b,
        _ => return unv(line_no, Some(height), "v0.3", "flat row miner is not a 33B address hex".into()),
    };
    let mut miner_a = [0u8; 33];
    miner_a.copy_from_slice(&miner_b);
    let toks = v["unit"]["toks"]
        .as_array()
        .map(|a| a.iter().filter_map(serde_json::Value::as_i64).collect::<Vec<i64>>())
        .unwrap_or_default();
    let prev = v["prev"].as_str().unwrap_or("");
    let anchor_ok = if height == 1 {
        Some(prev == tnet_core::tx::hex(anchor))
    } else {
        None
    };
    // duty face: the flat export carries the parent hash but NO body — the
    // vouch entries are honestly absent. At/after the stake-gate (or
    // window-batch) activation height the gated replay refuses such rows
    // (fail-closed) instead of settling a duty face the row cannot name.
    let prev_hash = match v["prev"].as_str().and_then(|p| hex_to_bytes(p).ok()) {
        Some(p) if p.len() == 32 => {
            let mut a = [0u8; 32];
            a.copy_from_slice(&p);
            Some(a)
        }
        _ => None,
    };
    let vouched = if v03::vouches_active_at(height) {
        Some(v["vouches_count"].as_u64().unwrap_or(0) > 0)
    } else {
        None
    };
    Parsed::Row(Row {
        ver: Ver::V03,
        height,
        ts: v["ts"].as_u64().unwrap_or(0),
        bits: v["bits"].as_u64().unwrap_or(0) as u32,
        miner: v03::addr_str(&miner_a),
        miner_addr: Some(miner_a),
        toks,
        cb_m,
        cb_s,
        gpu_verified: v["gpu_verified"].as_bool().unwrap_or(false),
        block_hash: v["hash"].as_str().unwrap_or("").to_string(),
        anchor_ok,
        vouched,
        gov: None,
        prev_hash,
        vouch_entries: None,
        // legacy JSONL face carries no bodies
        seal_votes: None,
    })
}

/// Preserved v0.2 legacy parse (frozen-archive path, semantics unchanged; a
/// malformed row is now recorded as unverifiable instead of silently dropped).
fn parse_v02_row(v: &Value, line_no: usize) -> Parsed {
    let missing = |f: &str| {
        unv(
            line_no,
            v["height"].as_u64(),
            "v0.2",
            format!("row missing field {f}"),
        )
    };
    let height = match v["height"].as_u64() {
        Some(x) => x,
        None => return missing("height"),
    };
    let ts = match v["ts"].as_u64() {
        Some(x) => x,
        None => return missing("ts"),
    };
    let bits = match v["bits"].as_u64() {
        Some(x) => x as u32,
        None => return missing("bits"),
    };
    let miner = match v["miner"].as_str() {
        Some(m) => m.chars().take(16).collect(),
        None => return missing("miner"),
    };
    let cb_m = match v["coinbase_miner"].as_u64() {
        Some(x) => x,
        None => return missing("coinbase_miner"),
    };
    let cb_s = match v["coinbase_stake"].as_u64() {
        Some(x) => x,
        None => return missing("coinbase_stake"),
    };
    Parsed::Row(Row {
        ver: Ver::V02,
        height,
        ts,
        bits,
        miner,
        miner_addr: None,
        toks: v["unit"]["toks"]
            .as_array()
            .map(|a| a.iter().filter_map(serde_json::Value::as_i64).collect())
            .unwrap_or_default(),
        cb_m,
        cb_s,
        gpu_verified: v["gpu_verified"].as_bool().unwrap_or(false),
        block_hash: String::new(),
        anchor_ok: None,
        vouched: None,
        gov: None,
        prev_hash: None,
        vouch_entries: None,
        seal_votes: None, // v0.2 legacy face carries no bodies
    })
}

// ---------------- VLDG binary walk ----------------

/// Walk a VLDG binary ledger record by record. Same gate as vidi-index /
/// vidi-verify: the node's own ledger is authoritative — ANY bad
/// record kills the whole run (Err -> die in main), it is never softened into
/// an "unverifiable row" (that tolerance belongs to the legacy JSONL line face
/// alone). Each record's face goes through the SAME dispatch as the JSONL face
/// rows: a leading '{' is an embedded legacy v0.2 block JSON payload, anything
/// else is the v0.3 binary wire. `rec.hash` plays the hash field for the same
/// cross-check the JSONL rows get. Semantic post-decode refusals (inactive-fee
/// surfaces, genesis red lines) still land in `unver` — those are content
/// verdicts, not container damage.
fn walk_vldg(
    raw: &[u8],
    rows: &mut Vec<Row>,
    unver: &mut Vec<Unverifiable>,
    anchor: &[u8; 32],
) -> Result<(), String> {
    let mut off = 0usize;
    let mut n = 0usize;
    while off < raw.len() {
        n += 1;
        let (rec, used) = match tnet_core::ledger_vldg::decode_record(&raw[off..]) {
            Ok(x) => x,
            Err(e) => return Err(format!("record at byte {off}: {e}")),
        };
        let parsed = if rec.head_only {
            // A pruned-chain record carries the
            // bare header — decode it and render the display row. Everything
            // the HTML face shows lives in the header (the gov column is
            // honestly absent: no body, no txs to count), and the hash is
            // self-verifying — decode_record already checked
            // sha256(face) == rec.hash, so rec.hash IS the block hash here.
            match v03::decode_header_v03(&rec.face) {
                Ok(h) => head_row_checks(h, &rec.hash, n, anchor, rec.gpu),
                Err(e) => {
                    return Err(format!(
                        "record {n} (byte {off}): head-only header does not decode ({e})"
                    ))
                }
            }
        } else if rec.face.first() == Some(&b'{') {
            match serde_json::from_slice::<Value>(&rec.face) {
                Ok(v) => parse_v02_row(&v, n),
                Err(e) => {
                    return Err(format!(
                        "record {n} (byte {off}): face does not decode (legacy JSON payload does not parse: {e})"
                    ))
                }
            }
        } else {
            let b: BlockV03 = match v03::decode_block_v03(&rec.face) {
                Ok(b) => b,
                Err(e) => {
                    return Err(format!(
                        "record {n} (byte {off}): face does not decode ({e})"
                    ))
                }
            };
            let hash_hex = v03::hash_str(&rec.hash);
            v03_row_checks(b, Some(&hash_hex), n, anchor, rec.gpu)
        };
        match parsed {
            Parsed::Row(r) => rows.push(r),
            Parsed::Unverifiable(u) => unver.push(u),
            Parsed::Skip => {}
        }
        off += used;
    }
    Ok(())
}

// ---------------- head-only rows ----------------

/// Post-decode checks and Row mapping for a HEAD-ONLY record: the same
/// judgment faces as `v03_row_checks`, minus everything only a body can
/// answer. The gov column is honestly absent (no txs to count); the block
/// hash is the record's self-verified hash (decode_record checked
/// sha256(face) == rec.hash on every read). Genesis red lines and the anchor
/// check judge the header alone, exactly like the full path — and they CAN
/// fire here: the marker-join shape starts records at an arbitrary base
/// height, including 0.
fn head_row_checks(
    h: v03::HeaderV03,
    rec_hash: &[u8; 32],
    line_no: usize,
    anchor: &[u8; 32],
    gpu: bool,
) -> Parsed {
    if !v03::FEES_ACTIVE && (h.base_fee != 0 || h.fee_burned != 0) {
        return unv(
            line_no,
            Some(h.height),
            "v0.3",
            "nonzero fee surface while fees are inactive (fail-closed)".into(),
        );
    }
    if !v03::vouches_active_at(h.height) && h.vouches_count > 0 {
        return unv(
            line_no,
            Some(h.height),
            "v0.3",
            "nonempty vouches while vouches are inactive (fail-closed)".into(),
        );
    }
    if h.height == 0 {
        if h.prev != [0u8; 32] {
            return unv(line_no, Some(0), "v0.3", "genesis row prev is not zeros".into());
        }
        let want = state_root_v03(&StateV03::default());
        if h.state_root != Some(want) {
            return unv(line_no, Some(0), "v0.3", "genesis state_root mismatch".into());
        }
        if v03::hash_str(rec_hash) != v03::hash_str(anchor) {
            return unv(line_no, Some(0), "v0.3", "genesis row hash != genesis anchor".into());
        }
    }
    let anchor_ok = if h.height == 1 {
        Some(h.prev == *anchor)
    } else {
        None
    };
    let (cb_m, cb_s) = v03::coinbase_for(h.height);
    let vouched = if v03::vouches_active_at(h.height) {
        Some(h.vouches_count > 0)
    } else {
        None
    };
    Parsed::Row(Row {
        ver: Ver::V03,
        height: h.height,
        ts: h.ts,
        bits: h.bits as u32,
        miner: v03::addr_str(&h.miner),
        miner_addr: Some(h.miner),
        toks: h.unit.toks.clone(),
        cb_m,
        cb_s,
        gpu_verified: gpu, // v0.3 feed = VLDG flags bit0 — same as full rows
        block_hash: v03::hash_str(rec_hash),
        anchor_ok,
        vouched,
        gov: None, // honestly absent: a head-only record carries no txs
        prev_hash: Some(h.prev),
        vouch_entries: None, // honestly absent: a head-only record carries no body
        seal_votes: None,    // honestly absent: a head-only record carries no body
    })
}

// ---------------- v0.3 emission conservation (fail-closed) ----------------

/// Coinbase-face conservation replay for the v0.3 face. The per-height emission
/// `coinbase_for(h)` is credited through the native escrow projection; the
/// SPEC-2 identity (claimed + outstanding + burned == credited miner share) and
/// the global balance/escrow identity must hold exactly or the whole snapshot
/// aborts. Signature, seal and tx-level replay (per-tx fee burn and tips
/// included) live in vidi-verify — the emission-vs-escrow identity is
/// independent of them, and the replay here intentionally carries empty bodies
/// (base_fee 0), so the fee era changes nothing on this face.
///
/// Duty face (stake gate, `v03::STAKE_GATE_ACTIVATION_HEIGHT`): rows decoded
/// from full block bodies (VLDG records, face rows) hand the gated settlement
/// the header's parent hash and the body's vouch entries — the same duty face
/// vidi-index replays with. Rows without a body (flat export rows, head-only
/// records) cannot name their duty face: at/after the activation height they
/// are REFUSED fail-closed instead of settling a duty_log the chain never
/// reached (below the activation height the duty branch is dead and the empty
/// face is bit-identical to the pre-gate replay). The gate burns every
/// un-earned stake slice into `burned`; the global identity below counts it.
///
/// Window-batched duty face (B5, `v03::VOUCH_BATCH_ACTIVATION_HEIGHT`): from
/// the batch activation height on the duty set is no longer the flat carried
/// signer list — it resolves through a replay-local verified-claim table
/// rebuilt from the block stream (first sightings install at the block's
/// commit, window references resolve against the table with bound signer and
/// anchor, a duplicate full-form re-carry of a TABLED claim is tolerated with
/// zero seeds). scan verifies NO signatures: the acceptance authority is the
/// node, replayed with full verification by vidi-index / vidi-verify — this
/// face resolves the duty set the settled roster scored. While the batch gate
/// ships `None` the resolver is dormant at every height and the legacy face
/// is byte-identical to the pre-batch replay.
fn v03_conservation(rows: &[Row]) -> Result<(), String> {
    v03_conservation_gated(rows, v03::VOUCH_BATCH_ACTIVATION_HEIGHT)
}

/// Sliding transport for the cold-start seal-vote alive window (the B-prune
/// hotfix) — the scanner-side twin of the indexer's `SealVoteAliveWindow`
/// and of the node's tail-cache wrapper. It carries NO rule of its own: the
/// alive predicate is tnet-core's [`v03::seal_vote_alive_set`], the one
/// implementation the node's scan and the auditor's replay mirror consume.
/// Each committed block is read once (the pure function over the one-block
/// window `[b, b+1)` answers that block's valid-vote signer set); a
/// per-address count folds the queued blocks into exactly the set union the
/// pure function takes over the whole window, so the amortized cost per
/// block is one push and one pop.
///
/// Read-point parity with the node wrapper: `None` below the draw pin (the
/// filter rides the draw-active gate — pre-pin faces stay byte-identical and
/// demand no window coverage); in the draw regime the window
/// `[max(1, h-K), h)` (K = [`v03::SEAL_VOTE_ALIVE_WINDOW`]) must be fully
/// covered — every height committed in order — or the read is a typed
/// refusal (the honest halt), never a silently shrunken window.
#[derive(Debug, Default)]
struct SealVoteAliveWindow {
    /// `(height, that block's valid-vote signer set)` for the committed
    /// blocks not yet retired, oldest first.
    queue: std::collections::VecDeque<(u64, Vec<[u8; 33]>)>,
    /// per address: how many queued blocks carry one of its valid votes.
    counts: BTreeMap<[u8; 33], usize>,
    /// the newest committed height.
    last: Option<u64>,
    /// set when a block arrived out of strict height order; read only in
    /// the draw regime (see [`SealVoteAliveWindow::push`]).
    tainted: bool,
}

/// The minimal block face [`v03::seal_vote_alive_set`] reads: only
/// `header.height` and `body.seal_votes` are consulted, every other field
/// is inert for the alive predicate.
fn alive_face(height: u64, votes: &[v03::SealVoteV03]) -> BlockV03 {
    BlockV03 {
        header: v03::HeaderV03 {
            height,
            prev: [0u8; 32],
            ts: 0,
            bits: 0,
            unit: v03::UnitV03 {
                seed: [0u8; 32],
                nonce: 0,
                prompt_sha: [0u8; 32],
                toks: vec![],
                logits_digest: [0u8; 32],
                pow_digest: [0u8; 32],
            },
            miner: [0u8; 33],
            tx_count: 0,
            tx_root: [0u8; 32],
            state_root: None,
            seals_count: 0,
            seals_root: [0u8; 32],
            vouches_count: 0,
            vouches_root: [0u8; 32],
            base_fee: 0,
            fee_burned: 0,
        },
        body: v03::BodyV03 {
            txs: vec![],
            seals: vec![],
            vouches: vec![],
            service_vouches: vec![],
            seal_votes: votes.to_vec(),
        },
    }
}

impl SealVoteAliveWindow {
    /// The lowest height the read point `h` needs — the node wrapper's
    /// `lo.max(1)` face (height 0 is the anchor, never a block face).
    fn lowest_needed(h: u64) -> u64 {
        h.saturating_sub(v03::SEAL_VOTE_ALIVE_WINDOW).max(1)
    }

    /// Commit one accepted block's seal votes into the window. A repeated or
    /// out-of-order height cannot be checked for coverage afterwards: it is
    /// REMEMBERED here and refused at the first draw-regime read — never at
    /// this commit point, so the pre-pin replay keeps exactly the failure
    /// faces it shipped with (below the pin nothing reads the window).
    fn push(&mut self, height: u64, votes: &[v03::SealVoteV03]) {
        if self.last.is_some_and(|last| height <= last) {
            self.tainted = true;
        }
        if self.last.is_none_or(|last| height > last) {
            self.last = Some(height);
        }
        // the pure function re-checks its own window: the one-block window
        // [h, h+1) answers exactly this block's valid-vote signers
        let signers: Vec<[u8; 33]> =
            v03::seal_vote_alive_set(std::slice::from_ref(&alive_face(height, votes)), height + 1)
                .into_iter()
                .collect();
        for a in &signers {
            *self.counts.entry(*a).or_insert(0) += 1;
        }
        self.queue.push_back((height, signers));
    }

    /// The alive set the transition at height `h` consumes (block `h` is not
    /// pushed yet). `draw_active` is the draw-active gate
    /// (`v03::verify_draw_active_at(h)` in production — the node wrapper's
    /// own gate): `false` answers `None` without touching the window (an
    /// empty set is NOT a neutral answer: it would empty the candidate pool
    /// and fork the replay from the node); `true` demands full coverage of
    /// `[max(1, h-K), h)`.
    fn alive_at(
        &mut self,
        h: u64,
        draw_active: bool,
    ) -> Result<Option<std::collections::BTreeSet<[u8; 33]>>, String> {
        if !draw_active {
            return Ok(None);
        }
        if self.tainted {
            return Err(
                "b-prune alive window: the committed blocks arrived out of strict height order \
                 (repeated or backwards height) — honest halt: the draw plan cannot be derived \
                 on a window whose coverage cannot be checked"
                    .to_string(),
            );
        }
        let lo = Self::lowest_needed(h);
        while self.queue.front().is_some_and(|(bh, _)| *bh < lo) {
            let (_, signers) = self.queue.pop_front().expect("front checked above");
            for a in &signers {
                let c = self
                    .counts
                    .get_mut(a)
                    .expect("the count tracks every queued signer");
                *c -= 1;
                if *c == 0 {
                    self.counts.remove(a);
                }
            }
        }
        // strict-order pushes + exactly (h - lo) queued blocks BELOW h,
        // the oldest at lo == the heights [lo, h) and nothing else. Only
        // entries below `h` count, so the check does not depend on the
        // caller's read/push order (a block already queued at or past `h`
        // can never paper over a gap inside the window). The span is 0 only
        // at h = 0 (the anchor height: an empty window by definition).
        let span = h.saturating_sub(lo);
        let below_h = self.queue.iter().filter(|(bh, _)| *bh < h).count() as u64;
        let covered = below_h == span
            && (span == 0 || self.queue.front().is_some_and(|(bh, _)| *bh == lo));
        if !covered {
            return Err(format!(
                "b-prune alive window: body faces [{lo}, {h}) are not fully covered at h={h} \
                 (queued {} blocks, oldest {:?}, newest {:?}) — honest halt: the draw plan \
                 cannot be derived on an incomplete window",
                self.queue.len(),
                self.queue.front().map(|(bh, _)| *bh),
                self.queue.back().map(|(bh, _)| *bh),
            ));
        }
        Ok(Some(self.counts.keys().copied().collect()))
    }
}

/// The injectable seam of [`v03_conservation`] (the `*_from` two-branch
/// convention): `batch_activation` overrides the shipped gate so the
/// window-batched duty path is end-to-end testable while the shipped constant
/// is `None`. Production passes the shipped constant unchanged.
fn v03_conservation_gated(rows: &[Row], batch_activation: Option<u64>) -> Result<(), String> {
    let batch_active = |h: u64| v03::vouch_batch_active_from(batch_activation, h);
    let mut st = StateV03::default();
    let mut emission = 0u128;
    // the cold-start alive window (B-prune hotfix): fed at every accepted
    // block's commit point, read right before that block's transition
    let mut alive_window = SealVoteAliveWindow::default();
    // The window-batched replay state: the claim table is a DERIVED CACHE of
    // the walked block stream — never consensus state — rebuilt in lock step
    // exactly as the node commits (first sightings install at the block's
    // commit point; `retain_in_window` trims expired anchors). The prev-link
    // spine feeds the K walk; the genesis anchor is resolved lazily so the
    // pre-batch path (every shipped height) never touches it.
    let mut claim_table = VouchClaimTableV03::new();
    let mut spine: BTreeMap<u64, [u8; 32]> = BTreeMap::new();
    let mut genesis_anchor_cache: Option<[u8; 32]> = None;
    for r in rows.iter().filter(|r| r.ver == Ver::V03) {
        let miner = match r.miner_addr {
            Some(a) => a,
            None => return Err(format!("v0.3 row h={} lost its miner identity", r.height)),
        };
        // spine feed for the walk: the row's recomputed block hash per height
        // (a flat row's junk `hash` field simply leaves a gap — the walk then
        // refuses fail-closed instead of guessing)
        if let Ok(hb) = hex_to_bytes(&r.block_hash) {
            if hb.len() == 32 {
                let mut bh = [0u8; 32];
                bh.copy_from_slice(&hb);
                spine.insert(r.height, bh);
            }
        }
        let mut anchor_cache = genesis_anchor_cache;
        let mut hash_at = |hh: u64| -> Option<[u8; 32]> {
            if hh == 0 {
                if anchor_cache.is_none() {
                    anchor_cache = v03::genesis_anchor().ok();
                }
                anchor_cache
            } else {
                spine.get(&hh).copied()
            }
        };
        // A gated height with no body has no duty face: refuse rather than
        // seed the roster / credit the duty with values the row never carried
        // (the batch gate needs the body for the same reason: the claim table
        // cannot be rebuilt from rows that name no entries). The refusal is
        // one channel for both gates — the stake gate and the window batch.
        let gated = v03::stake_gate_active_at(r.height) || batch_active(r.height);
        let entries: &[RowVouchEntry] = r.vouch_entries.as_deref().unwrap_or(&[]);
        // The verify pin's seal face rides the same channel: at/after the
        // pin the replay validator checks the distinct-key quorum and the
        // h+1 settlement replays from the body's carried votes, so a
        // body-less row has nothing lawful to settle from.
        let pinned = v03::verify_committee_active_at(r.height);
        if (gated && (r.vouch_entries.is_none() || r.prev_hash.is_none()))
            || (pinned && r.seal_votes.is_none())
        {
            return Err(format!(
                "h={}: stake-gate/verify-pin active but this row carries no block body (flat export row or head-only record) — the gated duty replay needs the parent hash and the body's vouch entries, and the pinned replay needs the body's seal votes; feed a full-body ledger (VLDG records or face rows)",
                r.height
            ));
        }
        // The duty face: at a batch-active height it resolves through the
        // claim table and the K prev-link walk (the pairs are the Phase 1
        // duty interface — (signer, anchor_height)); every other height keeps
        // the byte-identical legacy face (the carried signers as-is; a REF
        // entry cannot exist there — decode refuses it — and a hand-built row
        // naming one is refused fail-closed).
        let duty_pairs: Vec<([u8; 33], u64)> = if batch_active(r.height) {
            let (pairs, _deferred) = resolve_batch_duty(
                r.height,
                entries,
                &mut claim_table,
                &mut hash_at,
                v03::vouch_window_from(batch_activation, r.height),
            )?;
            pairs
        } else {
            for e in entries {
                if let RowVouchEntry::Ref { .. } = e {
                    return Err(format!(
                        "h={}: ref-form vouch entry is fail-closed before the batch activation height",
                        r.height
                    ));
                }
            }
            // legacy flats carry the implicit d=1 anchor (acceptance already
            // window-checked them; the pair shape just wraps them)
            entries
                .iter()
                .map(|e| (*e.signer(), r.height.saturating_sub(1)))
                .collect()
        };
        genesis_anchor_cache = anchor_cache;
        let (m, s) = v03::coinbase_for(r.height);
        emission += m as u128 + s as u128;
        // The cold-start alive window (B-prune hotfix): the scanner hands
        // its transition the SAME set the node's tail-cache scan hands its
        // own — `None` below the draw pin, the valid seal-vote signers of
        // the committed window blocks [h-K, h) in the draw regime, and a
        // typed refusal when the replay holds no body for a window height
        // (never a silently shrunken window). The rule is tnet-core's
        // `seal_vote_alive_set`; the sliding window only feeds it, so the
        // duty state the scanner replays is the node's own past the pin.
        let alive = alive_window.alive_at(r.height, v03::verify_draw_active_at(r.height))?;
        let seal_votes = r.seal_votes.as_deref().unwrap_or(&[]);
        st.advance_block_v03_duty(
            r.height,
            miner,
            &[],
            0,
            &[],
            &BlockDuty {
                prev_hash: r.prev_hash.unwrap_or([0u8; 32]),
                vouches: &duty_pairs,
                served: &[],
                // the body's carried seal verdicts verbatim (None on
                // body-less rows is refused above at/after the pin; below
                // the pin the core leaves them unused and replay stays
                // byte-identical)
                seal_votes,
            },
            alive.as_ref(),
        )?;
        // the commit point: the accepted block joins the alive window (the
        // next height's read needs it; a refused block never gets here)
        alive_window.push(r.height, seal_votes);
    }
    if emission == 0 {
        return Ok(()); // pure v0.2 export: nothing to replay
    }
    st.escrow_conservation_v03()?; // SPEC-2 identity, fail-closed
    let credited = st.coinbase_miner_total as u128 + st.coinbase_stake_total as u128;
    if credited != emission {
        return Err(format!(
            "replayed credit {credited} != emission schedule {emission}"
        ));
    }
    // Balance + escrow identity over the replayed projection: everything the
    // emission created sits in balances / locked / unlocking / pool / escrow
    // (outstanding) or has been burned — the escrow window burn
    // (`escrow_burned`) and, from the stake-gate activation height, the
    // gate's burn of every un-earned stake slice (`burned`). Nothing else.
    let outstanding: u64 = st
        .escrow
        .values()
        .flat_map(|v| v.iter())
        .map(|(_, a)| a)
        .sum();
    let held = st.balances.values().sum::<u64>() as u128
        + st.locked.values().sum::<u64>() as u128
        + st.unlocking.iter().map(|(_, a, _)| a).sum::<u64>() as u128
        + st.pool as u128
        + outstanding as u128
        + st.escrow_burned as u128
        + st.burned as u128;
    if held != emission {
        return Err(format!("held supply {held} != emitted {emission}"));
    }
    Ok(())
}

/// The window-batched duty resolver for the conservation replay — the SAME
/// walk/table discipline as tnet-core's `check_vouch_entry_batch` — MINUS
/// the signature/registry legs (scan verifies NO signatures; the acceptance
/// authority is the node, replayed by vidi-index / vidi-verify — this face
/// only needs the duty set the settled roster scored) — and WITH the
/// checker's forward-cap split (Phase 4: the cap is the checker's OWN
/// semantics, so this mirror reproduces the identical outcome or the
/// chain's duty face diverges). Rules, each fail-closed, in check order:
/// 1. at most `MAX_VOUCHES` entries, no signer twice;
/// 2. per entry the anchor resolves by walking prev-hash links up to
///    `window_k` deep through `hash_at` — `1 <= height - anchor_height <=
///    window_k` is enforced by the walk itself; no hit is the typed
///    "claim anchor not within the K window" refusal (BEFORE any table
///    access — an expired or orphaned claim never touches the index);
/// 3. Full: the claim digest binds the face fields; TABLED digest → a
///    tolerated duplicate sighting (Ref semantics, zero seeds — the ruled
///    duplicate-Full tolerance); untabled → a first sighting, subject to
///    the forward cap: only the FIRST
///    [`VOUCH_FIRST_SIGHTING_FORWARDS_PER_REQUEST`] fresh sightings of the
///    body (body order) install at the COMMIT point (after the whole body
///    resolved, so a reference inside the same body can never resolve a
///    claim first sighted in that same body — the node's commit
///    discipline) and earn their duty pair; the overflow is the DEFERRED
///    tail — zero seeds, zero duty (committee-backed or nothing), the
///    digest stays OUT of the table so later bodies re-present it, exactly
///    the checker's outcome;
/// 4. Ref: the table record must exist ("claim reference unknown"), and the
///    entry's signer AND anchor must equal the record's (bound-signer /
///    bound-anchor enforcement — a copied digest under a different signer is
///    a typed reject, never a re-credit). A Ref can never name a deferred
///    claim (the node's live face requires a table hit), so the cap cannot
///    orphan one.
///
/// The output: the pairs `(signer, anchor_height)` per FORWARDED carried
/// entry in body order — the Phase 1 duty interface — plus the deferred
/// digests in body order (the cross-face parity test pins this exact
/// split). Every refusal names the height and the reason.
fn resolve_batch_duty(
    height: u64,
    entries: &[RowVouchEntry],
    table: &mut VouchClaimTableV03,
    hash_at: &mut dyn FnMut(u64) -> Option<[u8; 32]>,
    window_k: u64,
) -> Result<(Vec<([u8; 33], u64)>, Vec<[u8; 32]>), String> {
    if entries.len() > v03::MAX_VOUCHES {
        return Err(format!(
            "h={height}: vouches {} exceed MAX_VOUCHES={}",
            entries.len(),
            v03::MAX_VOUCHES
        ));
    }
    let mut seen: std::collections::HashSet<[u8; 33]> = std::collections::HashSet::new();
    // one pair per forwarded entry, body order — a deferred entry's pair
    // stays None at the loop (committee-backed or nothing), so the output
    // is exactly the forwarded subset, the checker's own split
    let mut all_pairs: Vec<([u8; 33], u64)> = Vec::with_capacity(entries.len());
    let mut deferred: Vec<[u8; 32]> = Vec::new();
    // first sightings wait for the commit point: nothing installs until the
    // WHOLE body resolved
    let mut committed_sightings: Vec<VouchClaimRecordV03> = Vec::new();
    let mut committed_digests: Vec<[u8; 32]> = Vec::new();
    // fresh sightings so far in this body — the cap counts these in body
    // order, tabled duplicates and refs never consume one
    let mut fresh_seen = 0usize;
    for e in entries.iter() {
        if !seen.insert(*e.signer()) {
            return Err(format!("h={height}: duplicate vouch signer"));
        }
        // window FIRST, table NEVER before it: the anchor must resolve
        // within window_k steps of prev-hash links, else typed refusal
        let mut anchor_height: Option<u64> = None;
        for d in 1..=window_k {
            if height < d {
                break; // height - d underflows: that ancestor does not exist
            }
            let anchor_hash = match e {
                RowVouchEntry::Full { anchor_hash, .. } => *anchor_hash,
                RowVouchEntry::Ref { anchor_hash, .. } => *anchor_hash,
            };
            if hash_at(height - d) == Some(anchor_hash) {
                anchor_height = Some(height - d);
                break;
            }
        }
        let anchor_height = anchor_height.ok_or_else(|| {
            format!("h={height}: claim anchor not within the K window (walked {window_k} prev links)")
        })?;
        // every entry earns its pair UNLESS it is a deferred fresh sighting
        let mut pair = Some((*e.signer(), anchor_height));
        match e {
            RowVouchEntry::Full {
                signer,
                anchor_hash,
                work_nonce,
                work_logits,
            } => {
                let digest = v03::claim_digest_v03(signer, anchor_hash, work_nonce, work_logits);
                if !table.contains(&digest) {
                    if fresh_seen < v03::VOUCH_FIRST_SIGHTING_FORWARDS_PER_REQUEST {
                        fresh_seen += 1;
                        committed_sightings.push(VouchClaimRecordV03 {
                            signer: *signer,
                            anchor_hash: *anchor_hash,
                            anchor_height,
                            first_seen_height: height,
                        });
                        committed_digests.push(digest);
                    } else {
                        // the deferred tail: no install (the digest stays
                        // out of the table so later bodies re-present it
                        // as a first sighting), no duty pair
                        deferred.push(digest);
                        pair = None;
                    }
                }
                // else: tolerated duplicate full-form re-carry of a TABLED
                // claim — Ref semantics, zero seeds (template-race tolerance)
            }
            RowVouchEntry::Ref {
                signer,
                anchor_hash,
                claim_digest,
            } => {
                let record = table.get(claim_digest).ok_or_else(|| {
                    format!(
                        "h={height}: claim reference unknown (no verified first sighting)"
                    )
                })?;
                if record.signer != *signer {
                    return Err(format!(
                        "h={height}: claim reference signer mismatch (bound-signer violation)"
                    ));
                }
                if record.anchor_hash != *anchor_hash || record.anchor_height != anchor_height {
                    return Err(format!(
                        "h={height}: claim reference anchor mismatch (bound-anchor violation)"
                    ));
                }
            }
        }
        if let Some(p) = pair {
            all_pairs.push(p);
        }
    }
    // the commit point: the body resolved — the FORWARDED first sightings
    // install exactly as the node commits them (the deferred tail does
    // NOT — the digest stays untabled), then the expired-anchor trim runs
    for (digest, record) in committed_digests.into_iter().zip(committed_sightings) {
        table.insert(digest, record);
    }
    table.retain_in_window(height);
    // the pairs were already filtered at the loop (a deferred entry's
    // `pair` stayed None — committee-backed or nothing), so all_pairs IS
    // the forwarded subset in body order
    Ok((all_pairs, deferred))
}

// ---------------- aggregation ----------------

/// The ledger CONTAINER (whole-file dispatch verdict), kept separate from the
/// record-level mix: the container is named on stdout ("VLDG binary ledger"),
/// while the HTML face shows the record-level composition only — the two
/// layers are never mixed into one label (decided during review).
#[derive(Clone, Copy, PartialEq, Eq)]
enum Container {
    /// line-JSON: the v0.3 face lines and the v0.2 legacy rows, per line
    Jsonl,
    /// the node's VLDG binary ledger, walked record by record
    Vldg,
}

/// One miner's objective record — ledger-derived only.
///
/// Nothing here is a judgment score: block counts, the first/last block the
/// miner produced, and how many blocks it produced inside the chain's last
/// [`ROSTER_RECENT_WINDOW`] heights. The last field is an **activity
/// window**, NOT an uptime measure — the ledger carries no presence/
/// heartbeat signal, so an "online rate" cannot be derived and is left
/// untested rather than invented.
#[derive(Debug, Clone, PartialEq, Eq)]
struct MinRecord {
    miner: String,
    blocks: u64,
    first_h: u64,
    last_h: u64,
    last_ts: u64,
    blocks_recent: u64,
    /// Blocks whose acceptance carried the GPU bit (v0.2: export field;
    /// v0.3: VLDG record flags bit0). Pure passthrough — scan adds no
    /// interpretation beyond the bit's value.
    gpu_blocks: u64,
}

/// How many of the chain's trailing heights count as "recent" for the
/// roster's activity window.
const ROSTER_RECENT_WINDOW: u64 = 100;

struct Stats {
    n: usize,
    n02: usize,
    n03: usize,
    height_max: u64,
    supply_m: u128,
    supply_s: u128,
    miners: Vec<MinRecord>, // sorted desc by blocks, then miner asc
    gpu_ok: usize,
    gpu_ok03: usize,
    split_violations: usize,
    bits_current: u32,
    gaps: usize,
    dup_heights: usize,
    anchor_ok: Option<bool>,
    container: Container,
}

impl Stats {
    /// Record-level composition (the HTML face).
    fn ledger_kind(&self) -> &'static str {
        match (self.n02 > 0, self.n03 > 0) {
            (true, false) => "v0.2 legacy export",
            (false, true) => "v0.3 face ledger",
            (true, true) => "mixed v0.2+v0.3",
            (false, false) => "empty",
        }
    }

    /// Container label (the stdout face): a VLDG input names the container;
    /// a line-JSON input keeps the record-level label it has always shown.
    fn container_label(&self) -> &'static str {
        match self.container {
            Container::Vldg => "VLDG binary ledger",
            Container::Jsonl => self.ledger_kind(),
        }
    }
}

fn aggregate(rows: &[Row]) -> Stats {
    let mut supply_m = 0u128;
    let mut supply_s = 0u128;
    let mut per_miner: std::collections::BTreeMap<String, MinRecord> = Default::default();
    let mut gpu_ok = 0usize;
    let mut gpu_ok03 = 0usize;
    let mut violations = 0usize;
    let mut n02 = 0usize;
    let mut n03 = 0usize;
    let mut anchor_ok: Option<bool> = None;
    let mut heights03: std::collections::BTreeSet<u64> = Default::default();
    for r in rows {
        supply_m += r.cb_m as u128;
        supply_s += r.cb_s as u128;
        // the genesis row (h=0) carries the zero miner identity — it was not
        // mined, so it must not appear as a roster entry
        if !(r.ver == Ver::V03 && r.height == 0) {
            let e = per_miner.entry(r.miner.clone()).or_insert(MinRecord {
                miner: r.miner.clone(),
                blocks: 0,
                first_h: r.height,
                last_h: r.height,
                last_ts: r.ts,
                blocks_recent: 0,
                gpu_blocks: 0,
            });
            e.blocks += 1;
            if r.height < e.first_h {
                e.first_h = r.height;
            }
            if r.height > e.last_h {
                e.last_h = r.height;
                e.last_ts = r.ts;
            }
            if r.gpu_verified {
                e.gpu_blocks += 1;
            }
        }
        match r.ver {
            Ver::V02 => {
                n02 += 1;
                if r.gpu_verified {
                    gpu_ok += 1;
                }
                // red line: 70% miners / 30% stake / 0% developers — permanent
                if r.cb_m as u128 * 10 != REWARD_ATOMS as u128 * 7
                    || r.cb_s as u128 * 10 != REWARD_ATOMS as u128 * 3
                {
                    violations += 1;
                }
            }
            Ver::V03 => {
                n03 += 1;
                if r.gpu_verified {
                    gpu_ok03 += 1;
                }
                heights03.insert(r.height);
                // coinbase is derived from height; the split must still conserve
                // the per-height emission exactly (70/30 + D3 remainder clause)
                if r.cb_m as u128 + r.cb_s as u128 != v03::reward_at(r.height) as u128 {
                    violations += 1;
                }
                if r.anchor_ok == Some(false) {
                    anchor_ok = Some(false);
                } else if r.anchor_ok == Some(true) && anchor_ok.is_none() {
                    anchor_ok = Some(true);
                }
            }
        }
    }
    // chain coverage over the v0.3 face: heights 1..=max contiguous (an h=0
    // genesis row is additive), duplicates counted separately
    let max03 = heights03.iter().max().copied().unwrap_or(0);
    let gaps = if heights03.is_empty() {
        0
    } else {
        (1..=max03).filter(|h| !heights03.contains(h)).count()
    };
    let dup_heights = n03 - heights03.len();
    // activity window: blocks inside the chain's last ROSTER_RECENT_WINDOW
    // heights. SECOND pass because the cut depends on the chain's max height.
    let height_max_all = rows.iter().map(|r| r.height).max().unwrap_or(0);
    let recent_cut = height_max_all.saturating_sub(ROSTER_RECENT_WINDOW);
    for r in rows {
        if r.ver == Ver::V03 && r.height == 0 {
            continue;
        }
        if r.height > recent_cut {
            if let Some(e) = per_miner.get_mut(&r.miner) {
                e.blocks_recent += 1;
            }
        }
    }
    let mut miners: Vec<MinRecord> = per_miner.into_values().collect();
    miners.sort_by(|a, b| b.blocks.cmp(&a.blocks).then(a.miner.cmp(&b.miner)));
    Stats {
        n: rows.len(),
        n02,
        n03,
        height_max: rows.iter().map(|r| r.height).max().unwrap_or(0),
        supply_m,
        supply_s,
        gpu_ok,
        gpu_ok03,
        split_violations: violations,
        bits_current: rows.last().map(|r| r.bits).unwrap_or(0),
        gaps,
        dup_heights,
        anchor_ok,
        miners,
        container: Container::Jsonl, // main() overwrites with the dispatch verdict
    }
}

/// Unix seconds -> "YYYY-MM-DD HH:MM:SS" UTC (civil-from-days algorithm).
fn utc(ts: u64) -> String {
    let days = (ts / 86400) as i64;
    let rem = ts % 86400;
    let (h, mi, s) = (rem / 3600, (rem % 3600) / 60, rem % 60);
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146_096) / 365;
    let y = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = if m <= 2 { y + 1 } else { y };
    format!("{y:04}-{m:02}-{d:02} {h:02}:{mi:02}:{s:02}")
}

fn format_atoms(atoms: u128) -> String {
    let t = atoms / 1_000_000_000;
    let frac = (atoms % 1_000_000_000) / 10_000_000; // 2dp
    format!("{}.{:02}", t, frac)
}

/// v0.3 difficulty convention: work/target = 1 << bits (all-v2 from genesis).
fn work_of(bits: u32) -> String {
    if bits < 64 {
        (1u64 << bits).to_string()
    } else {
        "—".into() // out-of-range bits can only come from a tampered header
    }
}

fn short(s: &str) -> String {
    s.chars().take(16).collect()
}

/// The block-explorer face — the export rows re-read directly at
/// the JSON-Value level so the explorer carries the per-block fields the
/// scan Row model does not carry (prev hash, seal/tx/vouch counts, the
/// three body roots, fee burn). Latest 64 blocks, one zero-JS <details>
/// disclosure per block, rendered into blocks-page.html.
/// Network curve — per-block intervals and the difficulty step. Pure static
/// SVG, zero JS; palette rides CSS vars.
///
/// Honesty note: an "effective hashrate" figure (work / interval) is only
/// meaningful while the target is above the v1 floor. The v1 target is a
/// hex-prefix check (prims::check_target: the first bits/4 hex digits must
/// be zero), so at bits < 4 every candidate forward passes and the block
/// interval measures the fastest miner's single-unit latency plus assembly
/// overhead — NOT total network effort. The chain has sat on that floor
/// (bits=1) since h=91; bit-granularity retargeting (check_target_v2,
/// 30-block epochs, clamp low 1) takes over at RETARGET2_HEIGHT=1000.
/// Until then this face plots the interval itself, labeled as such.
fn net_curve_svg(rows: &[Row]) -> (String, usize) {
    let mut pts: Vec<(u64, u64, u32)> =
        rows.iter().map(|r| (r.height, r.ts, r.bits)).collect();
    pts.sort_by_key(|p| p.0);
    if pts.len() < 4 {
        return (String::new(), 0);
    }
    let pts = &pts[pts.len().saturating_sub(128)..];
    // the genesis row (h=0) carries snapshot semantics, not an interval sample;
    // keep intervals honest with a 60 s floor so one degenerate pair cannot
    // flatten the whole curve
    let mut pv: Vec<(u64, u64, u32)> = pts.to_vec();
    pv.retain(|p| p.0 > 0);
    let n = pv.len();
    let w = 1060.0f64;
    let hgt = 300.0f64;
    let pl = 74.0f64;
    let pr = 64.0f64;
    let pt = 16.0f64;
    let pb = 42.0f64;
    let mut ivs: Vec<f64> = Vec::with_capacity(n);
    for i in 1..n {
        let dt = (pv[i].1.saturating_sub(pv[i - 1].1)) as f64;
        ivs.push(dt.max(60.0));
    }
    let iv_max = ivs.iter().cloned().fold(0.0f64, f64::max).max(f64::MIN_POSITIVE);
    let bmin = pv[1..].iter().map(|p| p.2).min().unwrap_or(0);
    let bmax = pv[1..].iter().map(|p| p.2).max().unwrap_or(1);
    let brange = (bmax - bmin).max(1) as f64;
    let x = |i: usize| pl + (i as f64) * ((w - pl - pr) / ((n - 1) as f64));
    let yh = |v: f64| pt + (1.0 - v / iv_max) * (hgt - pt - pb);
    let yb = |b: u32| pt + (1.0 - (b as f64 - bmin as f64) / brange) * (hgt - pt - pb);
    let mut g = String::new();
    for k in 1..4 {
        let gy = pt + (k as f64 / 4.0) * (hgt - pt - pb);
        g.push_str(&format!(
            "<line x1=\"{pl}\" y1=\"{gy:.1}\" x2=\"{}\" y2=\"{gy:.1}\" stroke=\"var(--hair-2)\" stroke-width=\"1\"/>",
            w - pr
        ));
    }
    let hp: Vec<String> = ivs
        .iter()
        .enumerate()
        .map(|(i, v)| format!("{:.1},{:.1}", x(i + 1), yh(*v)))
        .collect();
    g.push_str(&format!(
        "<polyline points=\"{}\" fill=\"none\" stroke=\"var(--accent)\" stroke-width=\"2\"/>",
        hp.join(" ")
    ));
    let bp: Vec<String> = (1..n)
        .map(|i| format!("{:.1},{:.1}", x(i), yb(pts[i].2)))
        .collect();
    g.push_str(&format!(
        "<polyline points=\"{}\" fill=\"none\" stroke=\"var(--muted)\" stroke-width=\"1.4\" stroke-dasharray=\"3 4\"/>",
        bp.join(" ")
    ));
    for (i, v) in ivs.iter().enumerate() {
        g.push_str(&format!(
            "<circle cx=\"{:.1}\" cy=\"{:.1}\" r=\"2.6\" fill=\"var(--accent)\"><title>h={} · {:.0} s</title></circle>",
            x(i + 1),
            yh(*v),
            pv[i + 1].0,
            v
        ));
    }
    let h0 = pts.first().map(|p| p.0).unwrap_or(0);
    let h1 = pts.last().map(|p| p.0).unwrap_or(0);
    let iv_min = ivs.iter().cloned().fold(f64::INFINITY, f64::min);
    let iv_mean = ivs.iter().sum::<f64>() / (ivs.len().max(1) as f64);
    let mut svg = format!(
        "<svg viewBox=\"0 0 {w} {hgt}\" width=\"100%\" role=\"img\" aria-label=\"Network pace: block interval and difficulty over the last {n} blocks\">{g}"
    );
    svg.push_str(&format!(
        "<text x=\"{pl}\" y=\"{}\" font-family=\"monospace\" font-size=\"11\" fill=\"var(--accent-ink)\">{:.0} s</text>",
        pt + 10.0,
        iv_max
    ));
    svg.push_str(&format!(
        "<text x=\"{pl}\" y=\"{}\" font-family=\"monospace\" font-size=\"11\" fill=\"var(--muted)\">{:.0} s</text>",
        hgt - pb - 4.0, iv_min
    ));
    svg.push_str(&format!(
        "<text x=\"{}\" y=\"{}\" font-family=\"monospace\" font-size=\"11\" fill=\"var(--accent-ink)\" text-anchor=\"end\">mean {:.0} s</text>",
        w - pr,
        pt + 10.0,
        iv_mean
    ));
    svg.push_str(&format!(
        "<text x=\"{}\" y=\"{}\" font-family=\"monospace\" font-size=\"11\" fill=\"var(--muted)\" text-anchor=\"end\">{} bits</text>",
        w - pr,
        pt + 10.0,
        bmax
    ));
    svg.push_str(&format!(
        "<text x=\"{pl}\" y=\"{}\" font-family=\"monospace\" font-size=\"11\" fill=\"var(--muted)\">h={}</text>",
        hgt - pb + 24.0, h0
    ));
    svg.push_str(&format!(
        "<text x=\"{}\" y=\"{}\" font-family=\"monospace\" font-size=\"11\" fill=\"var(--muted)\" text-anchor=\"end\">h={}</text>",
        w - pr, hgt - pb + 24.0, h1
    ));
    svg.push_str(&format!(
        "<line x1=\"{pl}\" y1=\"{pt}\" x2=\"{pl}\" y2=\"{}\" stroke=\"var(--hair)\"/>",
        hgt - pb
    ));
    svg.push_str(&format!(
        "<line x1=\"{pl}\" y1=\"{}\" x2=\"{}\" y2=\"{}\" stroke=\"var(--hair)\"/></svg>",
        hgt - pb, w - pr, hgt - pb
    ));
    (svg, n)
}

const BLOCKS_PAGE: &str = include_str!("blocks-page.html");

fn render_blocks(text: &str, stats: &Stats, lang: &str) -> String {
    let mut blocks: Vec<(u64, Value)> = Vec::new();
    for line in text.lines() {
        let Ok(v) = serde_json::from_str::<Value>(line.trim()) else {
            continue; // the snapshot face already accounts bad lines loudly
        };
        let Some(h) = v.get("height").and_then(Value::as_u64) else {
            continue;
        };
        blocks.push((h, v));
    }
    blocks.sort_by_key(|(h, _)| std::cmp::Reverse(*h));
    blocks.truncate(64);

    let mut rows_html = String::new();
    for (h, v) in &blocks {
        let s = |k: &str| v.get(k).and_then(Value::as_str).unwrap_or("-");
        let n = |k: &str| v.get(k).and_then(Value::as_u64).unwrap_or(0);
        let gpu = v.get("gpu_verified").and_then(Value::as_bool).unwrap_or(false);
        let (hash, prev, miner) = (s("hash"), s("prev"), s("miner"));
        let (ts, bits) = (n("ts"), n("bits"));
        let unit = v.get("unit");
        let seal_word = if n("seals_count") == 1 {
            i18n::s(lang, "b_seal_one")
        } else {
            i18n::s(lang, "b_seal_many")
        };
        let gpu_cell = if gpu {
            format!("<span class=\"ok\">{}</span>", i18n::s(lang, "b_gpu_ok"))
        } else {
            "—".to_string()
        };
        let summary = i18n::fill(
            &i18n::s(lang, "b_summary_fmt"),
            &[
                ("h", &format!("<b>{h}</b>")),
                ("hash", &format!("<code>{}</code>", html_esc(hash))),
                ("t", &utc(ts)),
                ("tx", &n("tx_count").to_string()),
                ("seals", &n("seals_count").to_string()),
                ("seal", &seal_word),
                ("gpu", &gpu_cell),
            ],
        );
        rows_html.push_str(&format!(
            "<details>\n<summary>{summary}</summary>\n<table>\n"
        ));
        let row = |k: &str, val: String| {
            format!("<tr><th>{k}</th><td>{val}</td></tr>\n")
        };
        rows_html.push_str(&row(&i18n::s(lang, "b_d_height"), h.to_string()));
        rows_html.push_str(&row(
            &i18n::s(lang, "b_d_parent"),
            format!("<code>{}</code>", html_esc(&short(prev))),
        ));
        rows_html.push_str(&row(
            &i18n::s(lang, "b_d_diff"),
            format!("bits={bits} · work={}", html_esc(&work_of(bits as u32))),
        ));
        rows_html.push_str(&row(&i18n::s(lang, "b_d_time"), utc(ts)));
        rows_html.push_str(&row(
            &i18n::s(lang, "b_d_miner"),
            format!("<code>{}</code>", html_esc(miner)),
        ));
        rows_html.push_str(&row(
            &i18n::s(lang, "b_d_cb"),
            format!(
                "{} / {} VIDI",
                format_atoms(n("coinbase_miner") as u128),
                format_atoms(n("coinbase_stake") as u128)
            ),
        ));
        rows_html.push_str(&row(
            &i18n::s(lang, "b_d_fee"),
            format!("{} VIDI", format_atoms(n("fee_burned") as u128)),
        ));
        rows_html.push_str(&row(
            &i18n::s(lang, "b_d_body"),
            format!(
                "txs={} · seals={} · vouches={}",
                n("tx_count"),
                n("seals_count"),
                n("vouches_count")
            ),
        ));
        rows_html.push_str(&row(
            &i18n::s(lang, "b_d_roots"),
            format!(
                "<code>{}</code> · <code>{}</code> · <code>{}</code>",
                html_esc(&short(s("tx_root"))),
                html_esc(&short(s("seals_root"))),
                html_esc(&short(s("vouches_root")))
            ),
        ));
        let seed = unit
            .and_then(|u| u.get("seed"))
            .and_then(Value::as_str)
            .unwrap_or("-");
        let nonce = unit
            .and_then(|u| u.get("nonce"))
            .and_then(Value::as_u64)
            .unwrap_or(0);
        let powd = unit
            .and_then(|u| u.get("pow_digest"))
            .and_then(Value::as_str)
            .unwrap_or("-");
        rows_html.push_str(&row(
            &i18n::s(lang, "b_d_unit"),
            format!(
                "seed=<code>{}</code> · nonce={nonce} · pow=<code>{}</code>",
                html_esc(&short(seed)),
                html_esc(&short(powd))
            ),
        ));
        rows_html.push_str(&row(
            &i18n::s(lang, "b_d_gpu"),
            if gpu {
                i18n::s(lang, "b_d_gpu_yes")
            } else {
                i18n::s(lang, "b_d_gpu_no")
            },
        ));
        rows_html.push_str("</table>\n</details>\n");
    }

    // summary table: every block in the window, one row each (the disclosure
    // cards below carry the full per-block detail) — zero JS, plain table.
    let mut btable = format!(
        "<table class=\"bk\"><thead><tr><th>{}</th><th>{}</th><th>{}</th><th>{}</th><th>{}</th><th>{}</th><th>{}</th><th>{}</th></tr></thead>\n<tbody>\n",
        i18n::s(lang, "b_d_height"),
        i18n::s(lang, "b_th_hash"),
        i18n::s(lang, "i_th_time"),
        i18n::s(lang, "i_th_miner"),
        i18n::s(lang, "b_th_coinbase_ms"),
        i18n::s(lang, "b_th_tx"),
        i18n::s(lang, "b_th_seals"),
        i18n::s(lang, "b_th_gpu"),
    );
    for (h, v) in &blocks {
        let s = |k: &str| v.get(k).and_then(Value::as_str).unwrap_or("-");
        let n = |k: &str| v.get(k).and_then(Value::as_u64).unwrap_or(0);
        let gpu = v.get("gpu_verified").and_then(Value::as_bool).unwrap_or(false);
        let (hash, miner) = (s("hash"), s("miner"));
        let ts = n("ts");
        let gpu_cell = if gpu {
            i18n::s(lang, "b_yes")
        } else {
            "—".to_string()
        };
        btable.push_str(&format!(
            "<tr><td><b>{h}</b></td><td><code>{}</code></td><td>{}</td><td><code>{}…</code></td><td>{} / {} VIDI</td><td>{}</td><td>{}</td><td>{}</td></tr>\n",
            html_esc(&short(hash)),
            utc(ts),
            html_esc(&short(miner)),
            format_atoms(n("coinbase_miner") as u128),
            format_atoms(n("coinbase_stake") as u128),
            n("tx_count"),
            n("seals_count"),
            gpu_cell,
        ));
    }
    btable.push_str("</tbody>\n</table>\n");

    let rendered_at = utc(std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0));
    let sub = i18n::tf(
        lang,
        "b_sub",
        &[
            ("shown", &blocks.len().to_string()),
            ("tip", &stats.height_max.to_string()),
            ("at", &rendered_at),
        ],
    );
    i18n::fill(
        BLOCKS_PAGE,
        &[
            ("html_lang", i18n::html_lang(lang)),
            ("dir_attr", i18n::dir_attr(lang)),
            ("b_title", &i18n::s(lang, "b_title")),
            ("b_h1", &i18n::s(lang, "b_h1")),
            ("b_strap2", &i18n::s(lang, "b_strap2")),
            ("b_summary", &i18n::s(lang, "b_summary")),
            ("b_mainnet", &i18n::s(lang, "b_mainnet")),
            // genesis-day state face: the link text derives from the rendered
            // tip — height 0 (pre-genesis) keeps the "not launched yet" face,
            // any landed block flips to the live face. Static dictionary, no
            // clock: the strip cycle re-renders from the ledger, so the face
            // is always consistent with the blocks shown on the same page.
            (
                "b_mainnet_state",
                &if stats.height_max > 0 {
                    i18n::s(lang, "b_mainnet_live")
                } else {
                    i18n::s(lang, "b_mainnet_state")
                },
            ),
            ("b_api", &i18n::s(lang, "b_api")),
            ("b_rows", &i18n::s(lang, "b_rows")),
            ("b_raw", &i18n::s(lang, "b_raw")),
            ("b_all_h", &i18n::s(lang, "b_all_h")),
            ("b_all_note", &i18n::s(lang, "b_all_note")),
            ("b_older", &i18n::s(lang, "b_older")),
            ("b_sub", &sub),
            ("strap1", &i18n::s(lang, "strap1")),
            ("nav_aria", &i18n::s(lang, "nav_aria")),
            ("nav_items", &i18n::nav_items(lang)),
            ("foot_aria", &i18n::s(lang, "foot_aria")),
            ("foot_nav", &i18n::foot_nav(lang)),
            ("brand_home", &i18n::brand_home(lang)),
            ("blocks_table", &btable),
            ("rows_html", &rows_html),
        ],
    )
}

fn html_esc(s: &str) -> String {
    s.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
}

/// Read a captured pool stats reply (the exact JSON the pool's
/// `{"stats":null}` route serves). Offline by contract: the caller (the
/// snapshot pipeline) captures the file; scan never opens a socket. A file
/// that is not a pool stats snapshot is a hard error, same as an unknown
/// ledger format — fail-closed, never a silent empty face.
fn load_pool_stats(path: Option<&str>) -> Option<Value> {
    let p = path?;
    let raw = fs::read(p).unwrap_or_else(|e| die(&format!("open {}: {e}", p)));
    let v: Value =
        serde_json::from_slice(&raw).unwrap_or_else(|e| die(&format!("{p}: not JSON ({e})")));
    if v.get("stats")
        .and_then(|s| s.get("miners_table"))
        .map(serde_json::Value::is_array)
        != Some(true)
    {
        die(&format!("{p}: not a pool stats snapshot (missing stats.miners_table array)"));
    }
    Some(v)
}

/// The optional pool face. The pool figures are the pool's OWN
/// accounting, captured at snapshot time — rendered as-is and labeled
/// self-reported, distinct from the measured chain faces above (settlements
/// themselves are ordinary on-chain sends).
fn pool_section(pool: Option<&Value>, lang: &str) -> String {
    let Some(pool) = pool else {
        return String::new();
    };
    let s = &pool["stats"];
    let lag = if s["funding_lag"].as_bool().unwrap_or(false) {
        i18n::s(lang, "i_pool_lag_yes")
    } else {
        i18n::s(lang, "i_pool_lag_no")
    };
    let empty = Vec::new();
    let mut rows_html = String::new();
    for r in s["miners_table"].as_array().unwrap_or(&empty) {
        let banned = r["banned"].as_bool().unwrap_or(false);
        rows_html.push_str(&format!(
            "<tr><td>{}</td><td>{}</td><td>{}</td><td>{:.1}%</td><td>{}</td><td>{}</td><td>{}</td><td>{}</td><td>{}</td></tr>",
            html_esc(r["addr_short"].as_str().unwrap_or("—")),
            r["shares"].as_u64().unwrap_or(0),
            r["window_weight"].as_u64().unwrap_or(0),
            r["pct"].as_f64().unwrap_or(0.0),
            format_atoms(r["paid_cum"].as_u64().unwrap_or(0) as u128),
            format_atoms(r["paid_hwm"].as_u64().unwrap_or(0) as u128),
            r["spot_strikes"].as_u64().unwrap_or(0),
            r["fwd_strikes"].as_u64().unwrap_or(0),
            if banned {
                format!("<b>{}</b>", i18n::s(lang, "i_pool_banned"))
            } else {
                i18n::s(lang, "i_pool_active")
            },
        ));
    }
    format!(
        "<h2>{}</h2><table><tr><th>{}</th><th>{}</th></tr>\
         <tr><td>{}</td><td>{}</td></tr>\
         <tr><td>{}</td><td>{}</td></tr>\
         <tr><td>{}</td><td>{}</td></tr>\
         <tr><td>{}</td><td>{}</td></tr>\
         <tr><td>{}</td><td>{} / {} / {}</td></tr>\
         <tr><td>{}</td><td>{} / {} / {}</td></tr>\
         <tr><td>{}</td><td>{}</td></tr></table>\
         <h2>{}</h2><table><tr><th>{}</th><th>{}</th><th>{}</th><th>{}</th><th>{}</th><th>{}</th><th>{}</th><th>{}</th><th>{}</th></tr>{}\
         </table><p class=\"note\">{}</p>",
        i18n::s(lang, "i_pool_h"),
        i18n::s(lang, "i_th_property"),
        i18n::s(lang, "i_th_value"),
        i18n::s(lang, "i_pool_reg"),
        s["miners"].as_u64().unwrap_or(0),
        i18n::s(lang, "i_pool_committed"),
        s["committed"].as_u64().unwrap_or(0),
        i18n::s(lang, "i_pool_window"),
        s["window_weight"].as_u64().unwrap_or(0),
        i18n::s(lang, "i_pool_shares"),
        s["hits"].as_u64().unwrap_or(0),
        i18n::s(lang, "i_pool_spot"),
        s["spot_ok"].as_u64().unwrap_or(0),
        s["spot_fail"].as_u64().unwrap_or(0),
        s["spot_busy"].as_u64().unwrap_or(0),
        i18n::s(lang, "i_pool_rounds"),
        s["rounds_paid"].as_u64().unwrap_or(0),
        s["rounds_delinquent"].as_u64().unwrap_or(0),
        s["rounds_burned"].as_u64().unwrap_or(0),
        i18n::s(lang, "i_pool_lag"),
        lag,
        i18n::s(lang, "i_pool_miners_h"),
        i18n::s(lang, "i_th_miner"),
        i18n::s(lang, "i_th_shares"),
        i18n::s(lang, "i_th_window_weight"),
        i18n::s(lang, "i_th_window_share"),
        i18n::s(lang, "i_th_paid"),
        i18n::s(lang, "i_th_best"),
        i18n::s(lang, "i_th_spot"),
        i18n::s(lang, "i_th_fwd"),
        i18n::s(lang, "i_th_status"),
        rows_html,
        i18n::s(lang, "i_pool_note"),
    )
}

fn render(
    stats: &Stats,
    rows: &[Row],
    unver: &[Unverifiable],
    anchor: &[u8; 32],
    pool: Option<&Value>,
    lang: &str,
) -> String {
    let supply = stats.supply_m + stats.supply_s;
    let recent: Vec<&Row> = rows.iter().rev().take(20).collect();
    let bits_table: String = rows
        .iter()
        .rev()
        .take(30)
        .map(|r| {
            let rule = match r.ver {
                Ver::V02 => {
                    if r.height >= RETARGET2_HEIGHT {
                        "v2 (bit-granular)"
                    } else {
                        "v1 (hex-prefix)"
                    }
                }
                Ver::V03 => "v2 (bit-granular)",
            };
            format!(
                "<tr><td>{}</td><td>{}</td><td>{}</td><td>{}</td></tr>",
                r.height,
                r.bits,
                work_of(r.bits),
                rule
            )
        })
        .collect();
    // Share is over MINED blocks (the roster total), not over all rows: the
    // v0.3 genesis row is not a roster entry, so dividing by stats.n would
    // make the shares sum to less than 100%.
    let roster_total: u64 = stats.miners.iter().map(|m| m.blocks).sum();
    let roster: String = stats
        .miners
        .iter()
        .take(10)
        .map(|m| {
            let share = if roster_total == 0 {
                0.0
            } else {
                m.blocks as f64 * 100.0 / roster_total as f64
            };
            format!(
                "<tr><td>{}…</td><td>{}</td><td>{share:.1}%</td><td>{}</td><td>{}</td><td>{}</td><td>{}</td><td>{}</td></tr>",
                html_esc(&short(&m.miner)),
                m.blocks,
                m.first_h,
                m.last_h,
                utc(m.last_ts),
                m.blocks_recent,
                m.gpu_blocks,
            )
        })
        .collect();
    let _recent_rows: String = recent
        .iter()
        .map(|r| {
            // GPU-acceptance bit, both generations: v0.2 = export field,
            // v0.3 = VLDG record flags bit0 (decided in the 2026-11-28 review).
            let gpu = if r.gpu_verified { "✓" } else { "—" };
            // block hash (v0.3: block_hash_v03 = sha256(header)), shown truncated
            let hash = if r.block_hash.is_empty() {
                "—".to_string()
            } else {
                format!("{}…", &r.block_hash[..8])
            };
            // The vouch DISPLAY face — the carried count only, never
            // a verification claim (scan holds no registry; verification
            // lives in vidi-verify / vidi-index)
            let vouch = match r.vouched {
                Some(true) => "vouched",
                Some(false) => "unvouched",
                None => "n/a",
            };
            // The gov DISPLAY face — carried GOV-tx count at
            // activated heights, honestly absent otherwise (same
            // observation-only discipline: acceptance authority is the node)
            let gov = match r.gov {
                Some(n) => n.to_string(),
                None => "n/a".to_string(),
            };
            format!(
                "<tr><td>{}</td><td>{}</td><td>{}</td><td>{}</td><td>{}…</td><td>{:?}</td><td>{}</td><td>{}…</td><td>{}</td><td>{}</td></tr>",
                r.height,
                utc(r.ts),
                r.bits,
                work_of(r.bits),
                html_esc(&short(&r.miner)),
                r.toks,
                gpu,
                html_esc(&hash),
                vouch,
                gov
            )
        })
        .collect();

    // The block-network strip: one node per recent block, oldest to newest,
    // the growth direction left to right. Pure static SVG (zero JS — the
    // node facts ride native <title> tooltips), palette via CSS vars so the
    // dark scheme follows the page.
    // network curve: per-block intervals and the difficulty step. Pure
    // static SVG (zero JS); the interval is plotted as-is — during the v1
    // difficulty floor it reflects single-unit latency, not network effort
    // (see net_curve_svg doc comment).
    let (net_curve, curve_n) = net_curve_svg(rows);
    let n_c = recent.len();
    let node_w = 34.0f64;
    let gap = 20.0f64;
    let pad = 6.0f64;
    let svg_w = pad * 2.0 + n_c as f64 * node_w + n_c.saturating_sub(1) as f64 * gap + 42.0;
    let svg_h = 84.0f64;
    let mid = 30.0f64;
    let mut chain_parts = String::new();
    for (i, r) in recent.iter().rev().enumerate() {
        let x = pad + i as f64 * (node_w + gap);
        let cx = x + node_w / 2.0;
        if i > 0 {
            let px = pad + (i as f64 - 1.0) * (node_w + gap) + node_w;
            chain_parts.push_str(&format!(
                "<line x1=\"{px:.1}\" y1=\"{mid}\" x2=\"{x:.1}\" y2=\"{mid}\" stroke=\"var(--line)\" stroke-width=\"2\"/>"
            ));
        }
        let (fill, stroke, tcol) = if r.gpu_verified {
            ("var(--accent)", "none", "var(--bg)")
        } else {
            ("var(--card)", "var(--muted)", "var(--fg)")
        };
        let hash = if r.block_hash.is_empty() {
            "—".to_string()
        } else {
            format!("{}…", &r.block_hash[..8])
        };
        let title = i18n::tf(
            lang,
            "i_node_title",
            &[
                ("h", &r.height.to_string()),
                ("t", &utc(r.ts)),
                ("m", &html_esc(&short(&r.miner))),
                ("x", &html_esc(&hash)),
                (
                    "g",
                    &i18n::s(lang, if r.gpu_verified { "i_gpu_verified" } else { "i_verified" }),
                ),
            ],
        );
        chain_parts.push_str(&format!(
            "<g><title>{title}</title><rect x=\"{x:.1}\" y=\"{y:.1}\" width=\"34\" height=\"34\" rx=\"7\" fill=\"{fill}\" stroke=\"{stroke}\" stroke-width=\"1.5\"/><text x=\"{cx:.1}\" y=\"{ty:.1}\" text-anchor=\"middle\" font-family=\"monospace\" font-size=\"9.5\" fill=\"{tcol}\">{}</text></g>",
            r.height,
            y = mid - node_w / 2.0,
            ty = mid + 3.5,
        ));
    }
    // the growth arrow: the chain keeps growing past the newest node
    let arrow_x = pad + n_c as f64 * (node_w + gap);
    chain_parts.push_str(&format!(
        "<line x1=\"{ax:.1}\" y1=\"{mid}\" x2=\"{ax2:.1}\" y2=\"{mid}\" stroke=\"var(--muted)\" stroke-width=\"2\" stroke-dasharray=\"4 4\"/><path d=\"M{ax2:.1} {mid} l-7 -4 v8 z\" fill=\"var(--muted)\"/><text x=\"{ax2:.1}\" y=\"{ty:.1}\" text-anchor=\"middle\" font-family=\"monospace\" font-size=\"9\" fill=\"var(--muted)\">{next}</text>",
        ax = arrow_x,
        ax2 = arrow_x + 26.0,
        ty = mid - node_w / 2.0 + 3.5,
        next = i18n::s(lang, "i_next"),
    ));
    let chain_svg = format!(
        "<svg viewBox=\"0 0 {svg_w:.0} {svg_h:.0}\" width=\"100%\" role=\"img\" aria-label=\"{aria}\" style=\"max-width:{svg_w:.0}px\">{chain_parts}</svg>",
        aria = html_esc(&i18n::s(lang, "i_chain_aria")),
    );
    let chain_n = n_c;

    // headline GPU card: measured share from whichever face the export carries
    let (gpu_stat, gpu_sub) = if stats.n02 > 0 {
        (
            format!("{:.1}%", stats.gpu_ok as f64 * 100.0 / stats.n02 as f64),
            i18n::tf(
                lang,
                "i_gpu_sub",
                &[
                    ("a", &stats.gpu_ok.to_string()),
                    ("b", &stats.n02.to_string()),
                ],
            ),
        )
    } else if stats.n03 > 0 {
        (
            format!("{:.1}%", stats.gpu_ok03 as f64 * 100.0 / stats.n03 as f64),
            i18n::tf(
                lang,
                "i_gpu_sub",
                &[
                    ("a", &stats.gpu_ok03.to_string()),
                    ("b", &stats.n03.to_string()),
                ],
            ),
        )
    } else {
        (
            i18n::s(lang, "i_gpu_none"),
            i18n::s(lang, "i_gpu_sub_none"),
        )
    };

    // reward row: fixed under v0.2, per-height emission schedule under v0.3
    let mut reward = String::new();
    if stats.n02 > 0 {
        reward.push_str(&i18n::tf(
            lang,
            "i_rw_v02",
            &[("x", &format_atoms(REWARD_ATOMS as u128))],
        ));
    }
    if stats.n03 > 0 {
        if !reward.is_empty() {
            reward.push_str(" · ");
        }
        reward.push_str(&i18n::tf(
            lang,
            "i_rw_v03",
            &[
                ("r0", &format_atoms(v03::reward_at(1) as u128)),
                ("tail", &format_atoms(v03::REWARD_TAIL as u128)),
            ],
        ));
    }
    if reward.is_empty() {
        reward.push('—');
    }

    let gaps_note = if stats.n03 > 0 {
        let mut s = i18n::tf(
            lang,
            "i_gn_v03",
            &[
                ("h", &stats.height_max.to_string()),
                ("g", &stats.gaps.to_string()),
                ("d", &stats.dup_heights.to_string()),
                ("u", &unver.len().to_string()),
            ],
        );
        if stats.n02 > 0 {
            s.push_str(&i18n::s(lang, "i_gn_v02_suffix"));
        }
        s
    } else {
        i18n::s(lang, "i_gn_legacy")
    };

    let anchor_state = match stats.anchor_ok {
        Some(true) => i18n::s(lang, "i_anchor_ok"),
        Some(false) => i18n::s(lang, "i_anchor_bad"),
        None => i18n::s(lang, "i_anchor_na"),
    };
    let anchor8 = v03::hash_str(anchor);
    let premine = if stats.n03 > 0 {
        i18n::tf(
            lang,
            "i_pm_v03",
            &[("h", &anchor8[..8]), ("state", &anchor_state)],
        )
    } else {
        i18n::s(lang, "i_pm_legacy")
    };

    let audit_note = if stats.n03 > 0 {
        i18n::s(lang, "i_audit_note")
    } else {
        "The split is checked per block against the protocol constant; the audit fails loudly on any deviation. This is a protocol commitment, not a promise.".to_string()
    };

    let supply_note = if stats.n03 > 0 {
        let v03_m: u128 = rows
            .iter()
            .filter(|r| r.ver == Ver::V03)
            .map(|r| r.cb_m as u128)
            .sum();
        let v03_s: u128 = rows
            .iter()
            .filter(|r| r.ver == Ver::V03)
            .map(|r| r.cb_s as u128)
            .sum();
        let v02: u128 = rows
            .iter()
            .filter(|r| r.ver == Ver::V02)
            .map(|r| r.cb_m as u128 + r.cb_s as u128)
            .sum();
        let mut note = i18n::tf(
            lang,
            "i_sn_v03",
            &[
                ("n", &stats.n03.to_string()),
                ("m", &format_atoms(v03_m)),
                ("s", &format_atoms(v03_s)),
            ],
        );
        if stats.n02 > 0 {
            note.push_str(&i18n::tf(
                lang,
                "i_sn_v02_suffix",
                &[("v", &format_atoms(v02))],
            ));
        }
        note
    } else {
        i18n::s(lang, "i_sn_legacy")
    };

    let unverif_section = if unver.is_empty() {
        String::new()
    } else {
        let mut s = format!(
            "<h2>{}</h2><table><tr><th>{}</th><th>{}</th><th>{}</th><th>{}</th></tr>",
            i18n::s(lang, "i_unverif_h"),
            i18n::s(lang, "i_th_line"),
            i18n::s(lang, "i_th_height"),
            i18n::s(lang, "i_th_source"),
            i18n::s(lang, "i_th_reason"),
        );
        for u in unver {
            s.push_str(&format!(
                "<tr><td>{}</td><td>{}</td><td>{}</td><td>{}</td></tr>",
                u.line_no,
                u.height
                    .map(|h| h.to_string())
                    .unwrap_or_else(|| "—".into()),
                u.ver,
                html_esc(&u.reason)
            ));
        }
        s.push_str(&format!(
            "</table><p class=\"note\">{}</p>",
            i18n::s(lang, "i_unverif_note")
        ));
        s
    };
    let pool_section = pool_section(pool, lang);

    let rendered_at = utc(
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_secs())
            .unwrap_or(0),
    );
    let sub = i18n::tf(
        lang,
        "i_sub",
        &[("kind", stats.ledger_kind()), ("at", &rendered_at)],
    );
    let card_height = i18n::tf(lang, "i_card_height", &[("blocks", &stats.n.to_string())]);
    let curve_h = i18n::tf(lang, "i_curve_h", &[("n", &curve_n.to_string())]);
    let split_val = i18n::tf(
        lang,
        "i_a_split_val",
        &[
            ("m", &format_atoms(stats.supply_m)),
            ("s", &format_atoms(stats.supply_s)),
        ],
    );
    let viol = i18n::tf(lang, "i_a_viol", &[("n", &stats.n.to_string())]);
    let bits_note = i18n::tf(
        lang,
        "i_bits_note",
        &[("h", &RETARGET2_HEIGHT.to_string())],
    );
    let last_w = i18n::tf(
        lang,
        "i_th_last_w",
        &[("w", &ROSTER_RECENT_WINDOW.to_string())],
    );
    let roster_note = i18n::tf(
        lang,
        "i_roster_note",
        &[("w", &ROSTER_RECENT_WINDOW.to_string())],
    );
    let chain_h = i18n::tf(lang, "i_chain_h", &[("n", &chain_n.to_string())]);

    i18n::fill(
        include_str!("page.html"),
        &[
            ("html_lang", i18n::html_lang(lang)),
            ("dir_attr", i18n::dir_attr(lang)),
            ("i_title", &i18n::s(lang, "i_title")),
            ("brand_home", &i18n::brand_home(lang)),
            ("nav_aria", &i18n::s(lang, "nav_aria")),
            ("nav_items", &i18n::nav_items(lang)),
            ("strap1", &i18n::s(lang, "strap1")),
            ("strap2", &i18n::s(lang, "strap2")),
            ("i_h1", &i18n::s(lang, "i_h1")),
            ("i_sub", &sub),
            ("i_blocks_link", &i18n::s(lang, "i_blocks_link")),
            ("i_rows_link", &i18n::s(lang, "i_rows_link")),
            ("i_raw_link", &i18n::s(lang, "i_raw_link")),
            ("i_files_note", &i18n::s(lang, "i_files_note")),
            ("height", &stats.height_max.to_string()),
            ("supply", &format_atoms(supply)),
            ("i_card_height", &card_height),
            ("i_card_supply", &i18n::s(lang, "i_card_supply")),
            ("miners", &stats.miners.len().to_string()),
            ("i_card_miners", &i18n::s(lang, "i_card_miners")),
            ("gpu_stat", &gpu_stat),
            ("gpu_sub", &gpu_sub),
            ("bits", &stats.bits_current.to_string()),
            ("i_card_bits", &i18n::s(lang, "i_card_bits")),
            ("supply_note", &supply_note),
            ("i_curve_h", &curve_h),
            ("net_curve", &net_curve),
            ("i_curve_note", &i18n::s(lang, "i_curve_note")),
            ("i_audit_h", &i18n::s(lang, "i_audit_h")),
            ("i_th_property", &i18n::s(lang, "i_th_property")),
            ("i_th_measured", &i18n::s(lang, "i_th_measured")),
            ("i_a_reward", &i18n::s(lang, "i_a_reward")),
            ("reward_row", &reward),
            ("i_a_split", &i18n::s(lang, "i_a_split")),
            ("i_a_split_val", &split_val),
            ("i_a_viol", &viol),
            ("violations", &stats.split_violations.to_string()),
            ("i_a_cov", &i18n::s(lang, "i_a_cov")),
            ("gaps_note", &gaps_note),
            ("i_a_pre", &i18n::s(lang, "i_a_pre")),
            ("premine_row", &premine),
            ("audit_note", &audit_note),
            ("i_bits_h", &i18n::s(lang, "i_bits_h")),
            ("i_th_height", &i18n::s(lang, "i_th_height")),
            ("i_th_time", &i18n::s(lang, "i_th_time")),
            ("i_th_bits", &i18n::s(lang, "i_th_bits")),
            ("i_th_work", &i18n::s(lang, "i_th_work")),
            ("i_th_rule", &i18n::s(lang, "i_th_rule")),
            ("bits_table", &bits_table),
            ("i_bits_note", &bits_note),
            ("i_roster_h", &i18n::s(lang, "i_roster_h")),
            ("i_th_miner", &i18n::s(lang, "i_th_miner")),
            ("i_th_blocks", &i18n::s(lang, "i_th_blocks")),
            ("i_th_share", &i18n::s(lang, "i_th_share")),
            ("i_th_first_h", &i18n::s(lang, "i_th_first_h")),
            ("i_th_last_h", &i18n::s(lang, "i_th_last_h")),
            ("i_th_last_block", &i18n::s(lang, "i_th_last_block")),
            ("i_th_last_w", &last_w),
            ("i_th_gpu_blocks", &i18n::s(lang, "i_th_gpu_blocks")),
            ("roster", &roster),
            ("i_roster_note", &roster_note),
            ("i_chain_h", &chain_h),
            ("i_chain_note_pre", &i18n::s(lang, "i_chain_note_pre")),
            ("i_chain_note_link", &i18n::s(lang, "i_chain_note_link")),
            ("chain_svg", &chain_svg),
            ("unverif_section", &unverif_section),
            ("pool_section", &pool_section),
            ("foot_aria", &i18n::s(lang, "foot_aria")),
            ("foot_nav", &i18n::foot_nav(lang)),
        ],
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use tnet_core::tx::hex;

    /// The page.html template carries the unified chrome (nav +
    /// footer + language bar) as STATIC segments — the rendered face's chrome
    /// must be BYTE-IDENTICAL to the chrome deployed on
    /// network.vidichain.com (reference fixture = byte-copy of the deployed
    /// face's chrome blocks). Strip patches only data-ss cells on the
    /// homepage; for this face, regeneration now natively carries the chrome
    /// instead of relying on the deployment-time injection + canary.
    #[test]
    fn template_chrome_is_byte_identical_to_the_deployed_face() {
        let reference = include_str!("../tests/network_chrome_reference.html");
        // the reference is nav-block + "\n" + footer-block
        let foot_marker = "\n<footer>";
        let split = reference
            .find(foot_marker)
            .expect("reference carries the footer marker");
        let nav_ref = &reference[..split];
        let foot_ref = &reference[split + 1..];

        let a = anchor();
        let b = mk_block(1, a, 1_700_000_100, fixed_addr(0x44));
        let vldg = tnet_core::ledger_vldg::encode_record(
            &v03::block_hash_v03(&b).unwrap(),
            false,
            &v03::encode_block_v03(&b).unwrap(),
        );
        let (_, html) = scan_vldg(&vldg, &a);
        assert!(html.contains(nav_ref), "rendered nav chrome must be byte-identical to the deployed block");
        assert!(html.contains(foot_ref), "rendered footer chrome must be byte-identical to the deployed block");
    }

    /// The license notice that rides the chrome: it sits at the top of the
    /// reference fixture AND on the rendered face (the byte-pin compares
    /// fixture bytes against rendered bytes, so both must carry it
    /// identically — page.html holds the same block before its topbar nav).
    const CHROME_LICENSE: &str = concat!(
        "<!--\n",
        "Copyright 2026 The VIDI Project Authors\n",
        "SPDX-License-Identifier: Apache-2.0\n",
        "Licensed under the Apache License, Version 2.0 — see the LICENSE file\n",
        "shipped alongside this crate. You may not use this file except in\n",
        "compliance with the License.\n",
        "-->\n",
    );

    /// Regenerate the chrome reference fixture from a real render (the
    /// byte-identity test's documented fix path: the fixture is a byte-copy
    /// of the deployed face's chrome). Ignored by default — run explicitly
    /// after deliberately changing the chrome:
    ///   cargo test -p vidi-scan regenerate_chrome_reference -- --ignored
    #[test]
    #[ignore]
    fn regenerate_chrome_reference() {
        let a = anchor();
        let b = mk_block(1, a, 1_700_000_100, fixed_addr(0x44));
        let vldg = tnet_core::ledger_vldg::encode_record(
            &v03::block_hash_v03(&b).unwrap(),
            false,
            &v03::encode_block_v03(&b).unwrap(),
        );
        let (_, html) = scan_vldg(&vldg, &a);
        let nav_start = html.find("<nav aria-label=").expect("nav");
        let nav_end = html.find("</nav>").expect("nav close") + "</nav>".len();
        let foot_start = html.find("<footer>").expect("footer");
        let foot_end = html.find("</footer>").expect("footer close") + "</footer>".len();
        let out = format!(
            "{CHROME_LICENSE}{}\n{}\n",
            &html[nav_start..nav_end],
            &html[foot_start..foot_end]
        );
        let path = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/network_chrome_reference.html");
        std::fs::write(path, out).expect("write fixture");
    }

    /// Dev helper: dump the English index face to VIDI_SCAN_DUMP/ for a
    /// visual pass (ignored by default; no-op when the env var is unset).
    #[test]
    #[ignore]
    fn dump_lang_faces() {
        let Ok(dir) = std::env::var("VIDI_SCAN_DUMP") else {
            return;
        };
        let a = anchor();
        let b = mk_block(1, a, 1_700_000_100, fixed_addr(0x44));
        let vldg = tnet_core::ledger_vldg::encode_record(
            &v03::block_hash_v03(&b).unwrap(),
            false,
            &v03::encode_block_v03(&b).unwrap(),
        );
        let mut rows = Vec::new();
        let mut unver = Vec::new();
        walk_vldg(&vldg, &mut rows, &mut unver, &a).unwrap();
        let mut stats = aggregate(&rows);
        stats.container = Container::Vldg;
        let html = render(&stats, &rows, &unver, &a, None, "en");
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(std::path::Path::new(&dir).join("index.html"), html).unwrap();
    }

    /// The blocks face renders the single English face: html lang en,
    /// English labels, and no language bar or per-language link anywhere
    /// (the switcher and its subtrees are retired).
    #[test]
    fn blocks_face_renders_english_only() {
        let line = r#"{"height":1,"hash":"aabbccdd","prev":"00112233","miner":"vidi10128b4ba","ts":1700000100,"bits":4,"tx_count":1,"seals_count":2,"vouches_count":0,"gpu_verified":true,"coinbase_miner":35000000000,"coinbase_stake":15000000000,"fee_burned":0,"tx_root":"cc","seals_root":"dd","vouches_root":"ee","unit":{"seed":"12ab","nonce":7,"pow_digest":"34cd"}}"#;
        let stats = aggregate(&[]);
        let html = render_blocks(line, &stats, "en");
        assert!(html.contains("<html lang=\"en\">"), "blocks html lang");
        assert!(!html.contains("{b_"), "unfilled blocks token");
        assert!(!html.contains("{i_"), "unfilled i18n token");
        assert!(
            html.contains(&i18n::s("en", "b_d_height")),
            "the English detail label is present"
        );
        assert!(!html.contains("hreflang"), "no language bar rides the face");
        assert!(!html.contains("/ar/"), "no per-language subtree link");
    }

    /// The genesis-day mainnet-state link flips on the rendered tip, not a
    /// clock: height 0 (nothing landed) keeps the not-launched face, any
    /// landed block (height_max > 0) flips to the live key. Same page, same
    /// binary — the strip cycle re-renders from the ledger, so the link text
    /// is always consistent with the blocks the page shows.
    #[test]
    fn blocks_mainnet_state_derives_from_the_rendered_tip() {
        let line = r#"{"height":1,"hash":"aabbccdd","prev":"00112233","miner":"vidi10128b4ba","ts":1700000100,"bits":4,"tx_count":1,"seals_count":2,"vouches_count":0,"gpu_verified":true,"coinbase_miner":35000000000,"coinbase_stake":15000000000,"fee_burned":0,"tx_root":"cc","seals_root":"dd","vouches_root":"ee","unit":{"seed":"12ab","nonce":7,"pow_digest":"34cd"}}"#;
        let empty = aggregate(&[]);
        let html_pre = render_blocks(line, &empty, "en");
        assert!(
            html_pre.contains(&format!(
                "mainnet.html\">{}</a>",
                i18n::s("en", "b_mainnet_state")
            )),
            "tip 0 keeps the not-launched face"
        );
        assert!(
            !html_pre.contains(&format!(
                "mainnet.html\">{}</a>",
                i18n::s("en", "b_mainnet_live")
            )),
            "tip 0 must not claim the chain is live"
        );
        let mut landed = aggregate(&[]);
        landed.height_max = 1;
        let html_live = render_blocks(line, &landed, "en");
        assert!(
            html_live.contains(&format!(
                "mainnet.html\">{}</a>",
                i18n::s("en", "b_mainnet_live")
            )),
            "a landed block flips the face to live"
        );
        assert!(
            !html_live.contains(&format!(
                "mainnet.html\">{}</a>",
                i18n::s("en", "b_mainnet_state")
            )),
            "the live face must not say not-launched"
        );
    }

    /// The index face renders the single English face: html lang en,
    /// English labels, and no language bar or per-language link anywhere.
    #[test]
    fn index_face_renders_english_only() {
        let a = anchor();
        let b = mk_block(1, a, 1_700_000_100, fixed_addr(0x44));
        let vldg = tnet_core::ledger_vldg::encode_record(
            &v03::block_hash_v03(&b).unwrap(),
            false,
            &v03::encode_block_v03(&b).unwrap(),
        );
        let mut rows = Vec::new();
        let mut unver = Vec::new();
        walk_vldg(&vldg, &mut rows, &mut unver, &a).unwrap();
        let mut stats = aggregate(&rows);
        stats.container = Container::Vldg;
        let html = render(&stats, &rows, &unver, &a, None, "en");
        assert!(html.contains("<html lang=\"en\">"), "html lang attribute");
        assert!(!html.contains("{i_"), "unfilled i18n token");
        assert!(!html.contains("{b_"), "unfilled blocks token");
        assert!(!html.contains("hreflang"), "no language bar rides the face");
        assert!(!html.contains("/ar/"), "no per-language subtree link");
        assert!(
            html.contains(&i18n::s("en", "i_th_height")),
            "an English label is present"
        );
    }

    /// The pool face renders the pool's own stats reply — per-miner
    /// rows with the short address form, the window share, paid totals and
    /// the best-round high-water mark; absent input renders nothing and the
    /// face is honestly labeled self-reported.
    #[test]
    fn pool_section_renders_rows_and_hides_when_absent() {
        assert_eq!(pool_section(None, "en"), "");
        let pool = serde_json::json!({"stats": {
            "miners": 2, "committed": 1, "window_weight": 12, "hits": 3,
            "spot_ok": 5, "spot_fail": 0, "spot_busy": 1,
            "rounds_paid": 2, "rounds_delinquent": 0, "rounds_burned": 0,
            "funding_lag": false,
            "miners_table": [
                {"addr": "aabbccddeeff00112233", "addr_short": "aabbccdd…",
                 "shares": 4, "window_weight": 9, "pct": 75.0,
                 "paid_cum": 1234000000, "paid_hwm": 900000000,
                 "spot_strikes": 0, "fwd_strikes": 0, "banned": false},
                {"addr": "zz00", "addr_short": "zz00…",
                 "shares": 0, "window_weight": 0, "pct": 0.0,
                 "paid_cum": 777, "paid_hwm": 777,
                 "spot_strikes": 3, "fwd_strikes": 0, "banned": true}
            ]}});
        let html = pool_section(Some(&pool), "en");
        assert!(html.contains("aabbccdd…"), "short address form rides the row");
        assert!(html.contains("75.0%"), "window share is rendered");
        assert!(
            html.contains(&format_atoms(1_234_000_000)),
            "paid total formatted in atoms"
        );
        assert!(
            html.contains(&format_atoms(900_000_000)),
            "best-round high-water mark formatted"
        );
        assert!(html.contains("banned"), "banned status is visible");
        assert!(html.contains("self-reported"), "the face is honestly labeled");
        let mut lagged = pool.clone();
        lagged["stats"]["funding_lag"] = serde_json::json!(true);
        assert!(
            pool_section(Some(&lagged), "en").contains("waiting on pool wallet funding"),
            "funding lag states itself plainly"
        );
    }

    // The state tree gained the GovParams leaves, so the genesis header's
    // state_root moved; the anchor below is the post-change value.
    const ANCHOR_HEX: &str = "6eb7f8a6602e234e8c6d2ac5aa9d3aea2501dd8014fd9fcd9f1371d28d91ec36";

    fn anchor() -> [u8; 32] {
        v03::genesis_anchor().unwrap()
    }

    fn fixed_addr(tag: u8) -> [u8; 33] {
        let mut a = [0u8; 33];
        a[0] = 0x01;
        for b in a.iter_mut().skip(1) {
            *b = tag;
        }
        a
    }

    fn empty_body() -> tnet_core::v03::BodyV03 {
        tnet_core::v03::BodyV03 {
            txs: vec![],
            seals: vec![],
            vouches: vec![],
            service_vouches: vec![],
            seal_votes: vec![],
        }
    }

    /// Build a canonical empty v0.3 block at height h chained to `prev`.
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
            &empty_body(),
        )
        .unwrap()
    }

    /// v0.3 ledger line (A3 intermediate shape: {hash, face}).
    fn face_line(b: &BlockV03) -> String {
        let face = v03::encode_block_v03(b).unwrap();
        let hash = v03::block_hash_v03(b).unwrap();
        format!(
            "{{\"hash\":\"{}\",\"face\":\"{}\"}}",
            v03::hash_str(&hash),
            hex(&face)
        )
    }

    fn row(h: u64, bits: u32, miner: &str, cb_m: u64, cb_s: u64, gpu: bool) -> Row {
        Row {
            ver: Ver::V02,
            height: h,
            ts: 1_700_000_000 + h * 60,
            bits,
            miner: miner.chars().take(16).collect(),
            miner_addr: None,
            toks: vec![1, 2, 3, 4],
            cb_m,
            cb_s,
            gpu_verified: gpu,
            block_hash: String::new(),
            anchor_ok: None,
            vouched: None,
            gov: None,
            prev_hash: None,
            vouch_entries: None,
            seal_votes: None,
        }
    }

    // ---------------- legacy v0.2 path (preserved) ----------------

    #[test]
    fn split_audit_flags_only_real_violations() {
        let good = row(
            1,
            4,
            "aa",
            REWARD_ATOMS / 10 * 7,
            REWARD_ATOMS / 10 * 3,
            true,
        );
        let bad = row(2, 4, "bb", REWARD_ATOMS / 2, REWARD_ATOMS / 2, false);
        let s = aggregate(&[good, bad]);
        assert_eq!(s.split_violations, 1);
        assert_eq!(s.miners.len(), 2);
        assert_eq!(s.gpu_ok, 1);
        assert_eq!(s.height_max, 2);
        assert_eq!(s.n02, 2);
        assert_eq!(s.n03, 0);
    }

    #[test]
    fn utc_known_epoch() {
        assert_eq!(utc(0), "1970-01-01 00:00:00");
        assert_eq!(utc(1_700_000_000), "2023-11-14 22:13:20");
    }

    #[test]
    fn parses_real_row_shape() {
        let line = r#"{"height":7,"ts":1794795238,"bits":4,"unit":{"toks":[198,275,69,13]},
            "miner":"3637a91157d660489179e53352b8850f2537956ef179d3c5f1702e6f5a2b5fb8",
            "coinbase_miner":350000000000,"coinbase_stake":150000000000,"gpu_verified":true}"#;
        match parse_line(line, 1, &anchor()) {
            Parsed::Row(r) => {
                assert_eq!(r.height, 7);
                assert_eq!(r.miner, "3637a91157d66048");
                assert_eq!(r.cb_m + r.cb_s, REWARD_ATOMS);
                assert!(r.gpu_verified);
                assert_eq!(r.ver, Ver::V02);
            }
            _ => panic!("legacy flat row must parse"),
        }
    }

    // ---------------- dual-read dispatch ----------------

    /// A face slot carrying a JSON blob (leading `{`) is read as a legacy v0.2
    /// block — the sanctioned discriminator, no other magic bytes.
    #[test]
    fn face_with_json_blob_reads_as_v02() {
        let legacy = r#"{"height":3,"ts":1794795000,"bits":4,"unit":{"toks":[1,2,3,4]},
            "miner":"aa11","coinbase_miner":350000000000,"coinbase_stake":150000000000}"#;
        let line = format!("{{\"face\":\"{}\"}}", hex(legacy.as_bytes()));
        match parse_line(&line, 1, &anchor()) {
            Parsed::Row(r) => {
                assert_eq!(r.ver, Ver::V02);
                assert_eq!(r.height, 3);
            }
            _ => panic!("JSON blob in face must take the v0.2 path"),
        }
    }

    // ---------------- v0.3 face path ----------------

    fn three_chain() -> (Vec<BlockV03>, [u8; 33]) {
        let miner = fixed_addr(0x42);
        let mut blocks = Vec::new();
        let mut prev = anchor();
        for h in 1..=3u64 {
            let b = mk_block(h, prev, 1_794_000_000 + h * 60, miner);
            prev = v03::block_hash_v03(&b).unwrap();
            blocks.push(b);
        }
        (blocks, miner)
    }

    #[test]
    fn v03_face_rows_parse_and_derive_coinbase() {
        let (blocks, miner) = three_chain();
        let want_miner = v03::addr_str(&miner);
        for (i, b) in blocks.iter().enumerate() {
            let line = face_line(b);
            match parse_line(&line, i + 1, &anchor()) {
                Parsed::Row(r) => {
                    let h = (i + 1) as u64;
                    assert_eq!(r.ver, Ver::V03);
                    assert_eq!(r.height, h);
                    assert_eq!(r.bits, 4);
                    assert_eq!(r.miner, want_miner, "miner display only via addr_str");
                    assert_eq!(r.miner_addr, Some(miner));
                    let (m, s) = v03::coinbase_for(h);
                    assert_eq!(r.cb_m, m);
                    assert_eq!(r.cb_s, s);
                    // The shipped activation height is None — every
                    // height is inactive, so the display face is honestly
                    // absent (no test flips the global)
                    assert_eq!(r.vouched, None, "inactive height: no vouch claim");
                    // Same honest absence for the gov display face —
                    // GOV_ACTIVATION_HEIGHT is None, so no row invents a count
                    assert_eq!(r.gov, None, "inactive height: no gov count");
                    assert_eq!(r.cb_m + r.cb_s, v03::reward_at(h));
                    assert_eq!(
                        r.block_hash,
                        v03::hash_str(&v03::block_hash_v03(b).unwrap())
                    );
                    assert_eq!(r.anchor_ok, if h == 1 { Some(true) } else { None });
                    // A LINE-JSON v0.3 face carries no container-level
                    // GPU bit (only the VLDG record does), so this path stays
                    // false — honest absence, not an invented value.
                    assert!(!r.gpu_verified, "JSONL v0.3 face has no GPU bit");
                }
                _other => panic!("v0.3 face row must parse (got a different outcome)"),
            }
        }
    }

    #[test]
    fn v03_conservation_and_coverage() {
        let (blocks, _) = three_chain();
        let rows: Vec<Row> = blocks
            .iter()
            .enumerate()
            .map(|(i, b)| match parse_line(&face_line(b), i + 1, &anchor()) {
                Parsed::Row(r) => r,
                _ => panic!("must parse"),
            })
            .collect();
        v03_conservation(&rows).unwrap();
        let s = aggregate(&rows);
        assert_eq!(s.n03, 3);
        assert_eq!(s.gaps, 0);
        assert_eq!(s.dup_heights, 0);
        assert_eq!(s.split_violations, 0);
        assert_eq!(s.anchor_ok, Some(true));
        let emission: u128 = (1..=3u64).map(|h| v03::reward_at(h) as u128).sum();
        assert_eq!(s.supply_m + s.supply_s, emission);
    }

    // ---------------- stake-gate duty face (conservation replay) ----------------

    /// The rows' carried entry signers in order — the mechanical projection
    /// the pre-batch assertions judge (the entries' other fields belong to
    /// the batch resolver tests below).
    fn entry_signers(row: &Row) -> Option<Vec<[u8; 33]>> {
        row.vouch_entries
            .as_ref()
            .map(|es| es.iter().map(|e| *e.signer()).collect())
    }

    /// Hand-built v0.3 row for replay-only tests: the conservation replay
    /// reads ver / height / miner_addr / prev_hash / vouch_entries and
    /// recomputes emission from the height — everything else is display face.
    /// `signers` land as light Full entries (zero nonce/logits — only the
    /// signer projection matters on the legacy duty face).
    fn v03_row(h: u64, prev: Option<[u8; 32]>, signers: Option<Vec<[u8; 33]>>) -> Row {
        Row {
            ver: Ver::V03,
            height: h,
            ts: 1_794_000_000 + h * 60,
            bits: 4,
            miner: String::new(),
            miner_addr: Some(fixed_addr(0x42)),
            toks: vec![],
            cb_m: 0,
            cb_s: 0,
            gpu_verified: false,
            block_hash: String::new(),
            anchor_ok: None,
            vouched: None,
            gov: None,
            prev_hash: prev,
            vouch_entries: signers.map(|ss| {
                ss.into_iter()
                    .map(|s| RowVouchEntry::Full {
                        signer: s,
                        anchor_hash: [0u8; 32],
                        work_nonce: [0u8; 32],
                        work_logits: [0u8; 32],
                    })
                    .collect()
            }),
            seal_votes: None,
        }
    }

    /// A full replay row at a batch-active height: the row's own hash feeds
    /// the prev-link spine and the entries ride verbatim.
    fn v03_row_entries(
        h: u64,
        prev: Option<[u8; 32]>,
        own_hash: [u8; 32],
        entries: Vec<RowVouchEntry>,
    ) -> Row {
        Row {
            ver: Ver::V03,
            height: h,
            ts: 1_794_000_000 + h * 60,
            bits: 4,
            miner: String::new(),
            miner_addr: Some(fixed_addr(0x42)),
            toks: vec![],
            cb_m: 0,
            cb_s: 0,
            gpu_verified: false,
            block_hash: hex(&own_hash),
            anchor_ok: None,
            vouched: None,
            gov: None,
            prev_hash: prev,
            vouch_entries: Some(entries),
            seal_votes: None,
        }
    }

    /// A vouch with garbage signature bytes: scan verifies NO signatures —
    /// the parse face only needs the signer to ride the row (the node
    /// already refused invalid vouches before the block hit the ledger).
    fn gated_vouch(signer: [u8; 33], target: [u8; 32]) -> tnet_core::v03::VouchV03 {
        tnet_core::v03::VouchV03 {
            signer,
            block_hash: target,
            work_nonce: [0u8; 32],
            work_logits: [0u8; 32],
            sig: vec![0u8; tnet_core::keys::SIG_LEN],
        }
    }

    /// The stake-gate fix end to end: a full-body chain crossing the
    /// activation height replays the duty-aware face (gated rows carry the
    /// body's vouch entries, pre-gate rows keep the pre-gate face) and the
    /// conservation identity closes WITH the gate's burns counted. Pre-fix
    /// this died `held != emission` from the first gated block.
    #[test]
    fn gated_heights_replay_duty_aware_and_conserve_with_burns() {
        let a = anchor();
        let miner = fixed_addr(0x42);
        let signer = fixed_addr(0x60);
        let mut prev = a;
        let mut rows = Vec::new();
        for h in 1u64..=251 {
            let mut b = mk_block(h, prev, 1_794_000_000 + h * 60, miner);
            if v03::vouches_active_at(h) {
                let v = gated_vouch(signer, prev);
                let vid = v03::vouch_id_v03(&v).unwrap();
                b.body.vouches.push(v03::VouchEntryV03::Full(v));
                b.header.vouches_count = 1;
                b.header.vouches_root = v03::merkle_root(&[vid]);
            }
            prev = v03::block_hash_v03(&b).unwrap();
            match parse_line(&face_line(&b), h as usize, &a) {
                Parsed::Row(r) => rows.push(r),
                _ => panic!("gated chain row must parse"),
            }
        }
        // the duty face rides the row: a gated world's rows carry the body's
        // signers; the shipped pre-activation world (both gates None) carries
        // none — a body is still present, so the set is SOME and EMPTY
        let last = rows.last().unwrap();
        assert_eq!(last.height, 251);
        if v03::vouches_active_at(251) {
            assert_eq!(entry_signers(last), Some(vec![signer]));
        } else {
            assert_eq!(entry_signers(last), Some(vec![]));
        }
        // pre-gate rows keep the pre-gate face (vouches inactive below 250):
        // a body is present, so the set is SOME and EMPTY — not None
        assert_eq!(entry_signers(&rows[0]), Some(vec![]));
        // the identity closes with the gate burns in the held-side sum
        v03_conservation(&rows).unwrap();
    }

    /// Body-less rows (flat export rows, head-only records) replay fine below
    /// the gate and are REFUSED at/after it — fail-closed, with the error
    /// naming the missing-body problem and the remedy.
    #[test]
    fn bodyless_rows_refuse_at_gated_heights() {
        // below the gate: the duty branch is dead, no body needed
        let below = vec![
            v03_row(1, Some([9u8; 32]), None),
            v03_row(249, Some([9u8; 32]), None),
        ];
        v03_conservation(&below).unwrap();
        // at the gate: the flat export row has the parent hash but no body
        let line = format!(
            r#"{{"height":250,"prev":"{}","ts":1794000000,"bits":4,"unit":{{"toks":[1,2,3,4]}},"miner":"{}","coinbase_miner":35000000000,"coinbase_stake":15000000000,"fee_burned":0,"hash":"cc","gpu_verified":false,"vouches_count":0}}"#,
            hex(&[11u8; 32]),
            hex(&fixed_addr(0x42)),
        );
        let row250 = match parse_line(&line, 1, &anchor()) {
            Parsed::Row(r) => r,
            _ => panic!("flat export row must parse"),
        };
        assert!(
            row250.prev_hash.is_some(),
            "flat row carries the parent hash"
        );
        assert_eq!(row250.vouch_entries, None, "flat row has no body: no entries");
        if v03::stake_gate_active_at(250) {
            let err = v03_conservation(&[v03_row(249, Some([9u8; 32]), None), row250])
                .unwrap_err();
            assert!(err.contains("stake-gate"), "{err}");
            assert!(err.contains("no block body"), "{err}");
            assert!(err.contains("h=250"), "{err}");
        } else {
            // shipped pre-activation world: the duty branch is dead at every
            // height, so the body-less flat row replays like any other row
            v03_conservation(&[v03_row(249, Some([9u8; 32]), None), row250])
                .expect("body-less rows replay while the gate ships None");
        }
    }

    /// The None-vs-empty distinction at gated heights: a full-body row with
    /// ZERO carried vouches legitimately carries an empty signer set and
    /// replays fine — only a missing BODY (None) refuses.
    #[test]
    fn empty_body_signer_set_is_legitimate_at_gated_heights() {
        let rows = vec![
            v03_row(249, Some([9u8; 32]), None),
            v03_row(250, Some([9u8; 32]), Some(vec![])),
            v03_row(251, Some([9u8; 32]), Some(vec![fixed_addr(0x60)])),
        ];
        v03_conservation(&rows).unwrap();
    }

    // ---------------- window-batched duty face (claim-table replay) ----------------

    /// Deterministic fake spine tall enough for the K=8 window (the core
    /// `vouch_batch_tests` fixture shape): height h's hash is `bhash(h)`.
    fn bhash(h: u64) -> [u8; 32] {
        let mut b = [0u8; 32];
        b[0] = 0xB5;
        b[8..16].copy_from_slice(&h.to_le_bytes());
        b
    }

    /// The light Full row entry a decoded body produces (zero nonce/logits
    /// keep the digest deterministic for the ref-building tests).
    fn light_full(signer: [u8; 33], anchor: [u8; 32]) -> RowVouchEntry {
        RowVouchEntry::Full {
            signer,
            anchor_hash: anchor,
            work_nonce: [1u8; 32],
            work_logits: [2u8; 32],
        }
    }

    fn light_ref(signer: [u8; 33], anchor: [u8; 32], digest: [u8; 32]) -> RowVouchEntry {
        RowVouchEntry::Ref {
            signer,
            anchor_hash: anchor,
            claim_digest: digest,
        }
    }

    /// The digest of the light Full face — the same function the node's
    /// claim table keys on (`claim_digest_v03`).
    fn light_digest(e: &RowVouchEntry) -> [u8; 32] {
        match e {
            RowVouchEntry::Full {
                signer,
                anchor_hash,
                work_nonce,
                work_logits,
            } => v03::claim_digest_v03(signer, anchor_hash, work_nonce, work_logits),
            RowVouchEntry::Ref { claim_digest, .. } => *claim_digest,
        }
    }

    /// CROSS-FACE PARITY at activation-fill size (the Phase 4 pin): ONE
    /// body of MAX_VOUCHES (17) fresh first sightings — the guaranteed
    /// >4-sighting case — must produce the IDENTICAL capped outcome on
    /// every face: scan's signature-free resolver (pairs + deferred
    /// digests) == tnet-core's batch checker (duty_pairs + deferred tail).
    /// Both must forward exactly the FIRST 4 entries in body order and
    /// defer the 13-entry tail (zero seeds, zero pairs, NOT installed into
    /// either claim table). The same outcome shape the node live face, the
    /// boot replay, the index and the verify auditor derive — every face
    /// pins against this checker, so this test is the split's canonical
    /// statement.
    #[test]
    fn activation_fill_body_capped_outcome_matches_the_core_checker() {
        let mut entries_scan = Vec::new();
        let mut entries_core = Vec::new();
        let mut addrs = Vec::new();
        for i in 0..v03::MAX_VOUCHES {
            let (sk, pk) = tnet_core::keys::keypair_from_seed(&[0x50u8 + i as u8; 32]);
            let signer = v03::addr_bytes_of_pk(&pk);
            addrs.push(signer);
            entries_scan.push(light_full(signer, bhash(10)));
            let mut vv = tnet_core::v03::VouchV03 {
                signer,
                block_hash: bhash(10),
                work_nonce: [1u8; 32],
                work_logits: [2u8; 32],
                sig: vec![],
            };
            tnet_core::v03::sign_vouch(&sk, &pk, &mut vv).unwrap();
            entries_core.push(v03::VouchEntryV03::Full(vv));
        }
        assert_eq!(entries_scan.len(), 17, "the activation-fill body size");
        let pk_addrs = addrs.clone();
        let pk_of = move |a: &[u8; 33]| -> Option<Vec<u8>> {
            pk_addrs.iter().position(|x| x == a).map(|i| {
                let (_, pk) =
                    tnet_core::keys::keypair_from_seed(&[0x50u8 + i as u8; 32]);
                pk
            })
        };
        let mut hash_at = |hh: u64| -> Option<[u8; 32]> {
            if hh == 0 || hh > 40 {
                None
            } else {
                Some(bhash(hh))
            }
        };
        // scan's face: signature-free, commit inside
        let mut table_scan = VouchClaimTableV03::new();
        let (pairs_scan, deferred_scan) =
            resolve_batch_duty(12, &entries_scan, &mut table_scan, &mut hash_at, 8)
                .unwrap_or_else(|e| panic!("scan resolver refused the fill body: {e}"));
        // the checker's face (the commit is the caller's job — parity is
        // about the OUTCOME; the caller installs first_sightings only)
        let outcome = v03::check_vouch_entry_batch_gated(
            12,
            &entries_core,
            pk_of,
            hash_at,
            &VouchClaimTableV03::new(),
            8,
            v03::VOUCH_FIRST_SIGHTING_FORWARDS_PER_REQUEST,
            true,
        )
        .expect("core checker accepts the fill body");
        // duty pairs: exactly the forwarded prefix, body order
        assert_eq!(pairs_scan, outcome.duty_pairs, "duty pairs identical");
        assert_eq!(
            outcome.duty_pairs.len(),
            v03::VOUCH_FIRST_SIGHTING_FORWARDS_PER_REQUEST
        );
        assert_eq!(outcome.duty_pairs[0].0, addrs[0], "body order");
        assert_eq!(
            outcome.duty_pairs[3].0,
            addrs[3],
            "the fourth entry is the last forwarded one"
        );
        assert_eq!(outcome.duty_pairs.len(),
            v03::VOUCH_FIRST_SIGHTING_FORWARDS_PER_REQUEST
        );
        assert_eq!(outcome.duty_pairs[0].0, addrs[0], "body order");
        assert_eq!(
            outcome.duty_pairs[3].0,
            addrs[3],
            "the fourth entry is the last forwarded one"
        );
        // deferred tails: identical digests, body order
        let deferred_core: Vec<[u8; 32]> = outcome
            .deferred
            .iter()
            .map(|f| f.claim_digest)
            .collect();
        assert_eq!(deferred_scan, deferred_core, "deferred tails identical");
        assert_eq!(
            deferred_scan.len(),
            17 - v03::VOUCH_FIRST_SIGHTING_FORWARDS_PER_REQUEST
        );
        assert_eq!(
            deferred_scan[0],
            light_digest(&entries_scan[v03::VOUCH_FIRST_SIGHTING_FORWARDS_PER_REQUEST]),
            "the tail starts at the fifth body entry"
        );
        // and NEITHER table holds the deferred digests (the digest stays
        // out of the table so later bodies re-present the claim)
        for d in &deferred_scan {
            assert!(!table_scan.contains(d), "scan must not table the tail");
        }
        assert_eq!(
            table_scan.len(),
            v03::VOUCH_FIRST_SIGHTING_FORWARDS_PER_REQUEST,
            "scan installed exactly the forwarded subset"
        );
    }

    /// The replay rebuilds the identical claim table and duty pairs as the
    /// node: the same mixed Full/Ref chain resolved block by block through
    /// scan's signature-free resolver and through tnet-core's
    /// `check_vouch_entry_batch_gated` (the acceptance authority, with the
    /// same commit-point discipline) must produce equal pairs per block and
    /// equal table records at the end. Includes the seam-#5 tolerance: the
    /// duplicate full-form re-carry of the TABLED claim rides with zero new
    /// sightings in both.
    #[test]
    fn batch_mixed_chain_pairs_and_table_match_the_core_checker() {
        let (sk, pk) = tnet_core::keys::keypair_from_seed(&[0xB1u8; 32]);
        let signer = v03::addr_bytes_of_pk(&pk);
        let pk_of = |a: &[u8; 33]| -> Option<Vec<u8>> {
            if *a == signer {
                Some(pk.clone())
            } else {
                None
            }
        };
        let mut hash_at = |hh: u64| -> Option<[u8; 32]> {
            if hh == 0 || hh > 40 {
                None
            } else {
                Some(bhash(hh))
            }
        };
        // the claim: anchored at h=10, first-sighted at h=11, refs carry it
        // through d=2..=7, and h=18 re-carries it in FULL form (d=8, the
        // last window block — tolerated duplicate sighting)
        let mut v = tnet_core::v03::VouchV03 {
            signer,
            block_hash: bhash(10),
            work_nonce: [1u8; 32],
            work_logits: [2u8; 32],
            sig: vec![],
        };
        v03::sign_vouch(&sk, &pk, &mut v).unwrap();
        let digest = v03::claim_digest_of_full(&v);
        let full_light = RowVouchEntry::Full {
            signer,
            anchor_hash: bhash(10),
            work_nonce: [1u8; 32],
            work_logits: [2u8; 32],
        };
        let ref_light = light_ref(signer, bhash(10), digest);
        let plan: Vec<(u64, RowVouchEntry)> = (11..=17)
            .map(|h| {
                (
                    h,
                    if h == 11 {
                        full_light.clone()
                    } else {
                        ref_light.clone()
                    },
                )
            })
            .chain(std::iter::once((18u64, full_light.clone())))
            .collect();

        let mut table_scan = VouchClaimTableV03::new();
        let mut table_core = VouchClaimTableV03::new();
        for (h, e) in &plan {
            // scan's resolver (signature-free, commit inside)
            let (pairs_scan, deferred_scan) = resolve_batch_duty(
                *h,
                std::slice::from_ref(e),
                &mut table_scan,
                &mut hash_at,
                8,
            )
            .unwrap_or_else(|e| panic!("h={h}: scan resolver refused an honest body: {e}"));
            // the node's acceptance checker (signature-verifying, commit
            // separated — the caller commits after the block resolves)
            let entries_core = vec![match e {
                RowVouchEntry::Full {
                    signer,
                    anchor_hash,
                    work_nonce,
                    work_logits,
                } => {
                    let mut vv = tnet_core::v03::VouchV03 {
                        signer: *signer,
                        block_hash: *anchor_hash,
                        work_nonce: *work_nonce,
                        work_logits: *work_logits,
                        sig: vec![],
                    };
                    v03::sign_vouch(&sk, &pk, &mut vv).unwrap();
                    v03::VouchEntryV03::Full(vv)
                }
                RowVouchEntry::Ref {
                    signer,
                    anchor_hash,
                    claim_digest,
                } => v03::VouchEntryV03::Ref(tnet_core::v03::VouchRefV03 {
                    signer: *signer,
                    anchor_hash: *anchor_hash,
                    claim_digest: *claim_digest,
                }),
            }];
            let outcome = v03::check_vouch_entry_batch_gated(
                *h,
                &entries_core,
                pk_of,
                hash_at,
                &table_core,
                8,
                v03::VOUCH_FIRST_SIGHTING_FORWARDS_PER_REQUEST,
                true,
            )
            .unwrap_or_else(|e| panic!("h={h}: core checker refused the same body: {e}"));
            assert_eq!(
                pairs_scan, outcome.duty_pairs,
                "h={h}: duty pairs must match the node's checker"
            );
            // the deferred tails must match too (empty on this single-entry
            // plan — the >4-sighting parity pin below exercises the tail)
            assert!(
                deferred_scan
                    == outcome
                        .deferred
                        .iter()
                        .map(|f| f.claim_digest)
                        .collect::<Vec<_>>(),
                "h={h}: deferred tails must match the node's checker"
            );
            for fs in &outcome.first_sightings {
                table_core.insert(
                    fs.claim_digest,
                    VouchClaimRecordV03 {
                        signer: fs.signer,
                        anchor_hash: fs.anchor_hash,
                        anchor_height: fs.anchor_height,
                        first_seen_height: *h,
                    },
                );
            }
            table_core.retain_in_window(*h);
            // exactly one first sighting (h=11); the duplicate-Full at h=18
            // adds none. The record retires after the h=18 COMMIT: tip =
            // anchor + K means no future block can still carry it (the
            // tolerated re-carry resolved against the pre-commit table)
            let want = if *h < 18 { 1 } else { 0 };
            assert_eq!(table_scan.len(), want, "h={h}: scan table size");
            assert_eq!(table_core.len(), want, "h={h}: core table size");
            if *h == 17 {
                // both tables hold the SAME record for the SAME digest —
                // compared at the last in-window tip (h=18's commit retires
                // the record from both, the trim stays symmetric)
                let rec_scan = table_scan.get(&digest).unwrap();
                let rec_core = table_core.get(&digest).unwrap();
                assert_eq!(rec_scan, rec_core);
                assert_eq!(rec_scan.anchor_height, 10);
                assert_eq!(rec_scan.first_seen_height, 11);
            }
        }
    }

    /// Unresolved and expired references refuse fail-closed, naming the
    /// height and the reason (S4 §1.2: the A1 bodyless-refuse channel).
    #[test]
    fn unresolved_and_expired_refs_refuse_fail_closed() {
        let signer = fixed_addr(0x60);
        let mut hash_at = |hh: u64| -> Option<[u8; 32]> {
            if hh == 0 || hh > 40 {
                None
            } else {
                Some(bhash(hh))
            }
        };
        let mut table = VouchClaimTableV03::new();
        // an anchor at h=10 resolves (d=2 from h=12), but the digest was
        // never first-sighted: "claim reference unknown"
        let ghost = light_ref(signer, bhash(10), [0xEE; 32]);
        let err = resolve_batch_duty(12, &[ghost], &mut table, &mut hash_at, 8).unwrap_err();
        assert!(err.contains("h=12"), "{err}");
        assert!(err.contains("claim reference unknown"), "{err}");
        // expired: the claim's window closed at h=18; a ref at h=19 walks
        // d=9 > K=8 and dies at the WINDOW walk — before any table access
        let claimed_anchor = bhash(10);
        let digest = light_digest(&light_full(signer, claimed_anchor));
        let mut table2 = VouchClaimTableV03::new();
        table2.insert(
            digest,
            VouchClaimRecordV03 {
                signer,
                anchor_hash: claimed_anchor,
                anchor_height: 10,
                first_seen_height: 11,
            },
        );
        let late = light_ref(signer, claimed_anchor, digest);
        let err = resolve_batch_duty(19, &[late], &mut table2, &mut hash_at, 8).unwrap_err();
        assert!(err.contains("h=19"), "{err}");
        assert!(err.contains("claim anchor not within the K window"), "{err}");
    }

    /// End to end through the conservation replay at an INJECTED batch
    /// activation (the `*_from` two-branch convention — the shipped constant
    /// is never touched): a spine + full-first-sighting + refs + a duplicate
    /// full-form re-carry conserves; the same rows through the SHIPPED
    /// wrapper replay the legacy face — and a row naming a REF entry at a
    /// shipped-gate height is refused fail-closed (defensive: decode never
    /// admits one there).
    #[test]
    fn batch_active_chain_conserves_through_the_claim_table() {
        let signer = fixed_addr(0x60);
        // rows h=1..=10 lay the spine; h=11 first sighting (anchor h=10);
        // h=12 ref; h=13 duplicate full re-carry (d=3, tolerated)
        let mut rows: Vec<Row> = (1..=10u64)
            .map(|h| {
                v03_row_entries(h, Some(bhash(h - 1)), bhash(h), vec![])
            })
            .collect();
        let full = light_full(signer, bhash(10));
        let digest = light_digest(&full);
        rows.push(v03_row_entries(11, Some(bhash(10)), bhash(11), vec![full.clone()]));
        rows.push(v03_row_entries(
            12,
            Some(bhash(11)),
            bhash(12),
            vec![light_ref(signer, bhash(10), digest)],
        ));
        rows.push(v03_row_entries(
            13,
            Some(bhash(12)),
            bhash(13),
            vec![full.clone()],
        ));
        // injected activation: the batch branch resolves the window face
        v03_conservation_gated(&rows, Some(11)).unwrap();
        // shipped wrapper (None): every height takes the LEGACY face — the
        // carried signers ride as-is, the claim table never activates; the
        // same rows conserve byte-identically to the pre-batch replay
        // (the h=12 REF row is impossible through decode at a shipped-gate
        // height, so the legacy face here sees Full entries only)
        let mut shipped_rows = rows.clone();
        shipped_rows[11].vouch_entries = Some(vec![full.clone()]);
        v03_conservation(&shipped_rows).unwrap();
        // the defensive legacy refusal: a hand-built row naming a REF entry
        // at a shipped-gate height dies loudly, naming the height
        let err = v03_conservation(&rows).unwrap_err();
        assert!(err.contains("h=12"), "{err}");
        assert!(err.contains("fail-closed before the batch activation height"), "{err}");
    }

    /// Shipped-constant pin: the batch gate fired at 300, so heights below
    /// it stay dormant (legacy face, legacy window) and heights at/above it
    /// go batch-active with the K window (the wrapper passes the shipped
    /// constant through unchanged).
    #[test]
    fn batch_gate_fired_splits_dormant_and_active() {
        assert_eq!(v03::VOUCH_BATCH_ACTIVATION_HEIGHT, Some(300));
        for h in [0u64, 1, 299] {
            assert!(!v03::vouch_batch_active_at(h), "below-gate at h={h}");
            assert_eq!(v03::vouch_window_at(h), v03::VOUCH_WINDOW);
        }
        for h in [300u64, 2500, u64::MAX] {
            assert!(v03::vouch_batch_active_at(h), "fired gate at h={h}");
            assert_eq!(v03::vouch_window_at(h), v03::VOUCH_BATCH_K);
        }
        // at sub-gate heights the shipped wrapper and an explicit None
        // injection are the same face: a legacy vouch-carrying chain
        // conserves through both
        let rows = vec![
            v03_row(1, Some(anchor()), Some(vec![fixed_addr(0x60)])),
            v03_row(2, Some([9u8; 32]), Some(vec![])),
        ];
        v03_conservation(&rows).unwrap();
        v03_conservation_gated(&rows, None).unwrap();
    }

    #[test]
    fn v03_gap_and_duplicate_heights_counted() {
        let miner = fixed_addr(0x42);
        let mut prev = anchor();
        let mut rows = Vec::new();
        for (i, h) in [1u64, 3, 3].into_iter().enumerate() {
            let line_no = i + 1;
            let b = mk_block(h, prev, 1_794_000_000 + h * 60, miner);
            prev = v03::block_hash_v03(&b).unwrap();
            match parse_line(&face_line(&b), line_no, &anchor()) {
                Parsed::Row(r) => rows.push(r),
                _ => panic!("must parse"),
            }
        }
        let s = aggregate(&rows);
        assert_eq!(s.gaps, 1, "height 2 missing");
        assert_eq!(s.dup_heights, 1, "height 3 twice");
    }

    #[test]
    fn v03_hash_field_mismatch_is_unverifiable() {
        let (blocks, _) = three_chain();
        let face = hex(&v03::encode_block_v03(&blocks[0]).unwrap());
        let line = format!("{{\"hash\":\"{:0>64}\",\"face\":\"{}\"}}", "00", face);
        match parse_line(&line, 1, &anchor()) {
            Parsed::Unverifiable(u) => {
                assert_eq!(u.height, Some(1));
                assert_eq!(u.ver, "v0.3");
                assert!(u.reason.contains("hash"), "{u:?}");
            }
            _ => panic!("tampered hash field must be flagged"),
        }
    }

    /// Contract 6, post-activation (fees active): a nonzero fee surface no
    /// longer marks a row unverifiable — fees are ACTIVE, so the era gate is
    /// gone and the face parses as an ordinary row. The per-tx fee surface
    /// (burn, tips, the header's fee_burned claim) is audited by vidi-verify,
    /// not here; the point of this test is only that nothing panics and
    /// nothing silently drops.
    #[test]
    fn v03_nonzero_fee_faces_parse_as_rows_not_panic() {
        let (blocks, miner) = three_chain();
        // header-level: base_fee=1 (encode_header carries no fee gate, decode
        // accepts, and the activation retired the era mark)
        let mut b = blocks[0].clone();
        b.header.base_fee = 1;
        let line = face_line(&b);
        match parse_line(&line, 1, &anchor()) {
            Parsed::Row(r) => assert_eq!(r.height, 1),
            Parsed::Unverifiable(_) | Parsed::Skip => {
                panic!("a nonzero base_fee face must parse as a row post-activation")
            }
        }
        // tx-level: a send carrying fee=1 parses the same way (header counts
        // must track the body — the codec enforces them)
        let mut b2 = blocks[1].clone();
        let tx = tnet_core::v03::TxV03 {
            htlc: None,
            kind: v03::TX_KIND_SEND,
            from: miner,
            nonce: 0,
            fee: 1,
            to: fixed_addr(0x43),
            amount: 5,
            ops: vec![],
            gov: None,
            challenge: None,
            first_pk: None,
            sig: vec![0u8; tnet_core::keys::SIG_LEN],
        };
        b2.header.tx_count = 1;
        b2.header.tx_root = v03::merkle_root(&[v03::tx_id_v03(&tx).unwrap()]);
        b2.body.txs.push(tx);
        let line2 = face_line(&b2);
        match parse_line(&line2, 2, &anchor()) {
            Parsed::Row(r) => assert_eq!(r.height, 2),
            Parsed::Unverifiable(_) | Parsed::Skip => {
                panic!("a fee-paying tx face must parse as a row post-activation")
            }
        }
    }

    /// Contract 6: vouches are fail-closed inactive — nonempty vouches must be
    /// flagged unverifiable, never a panic.
    #[test]
    fn v03_nonempty_vouches_are_unverifiable() {
        let (blocks, signer) = three_chain();
        let mut b = blocks[2].clone();
        let v = tnet_core::v03::VouchV03 {
            signer,
            block_hash: v03::block_hash_v03(&blocks[0]).unwrap(),
            work_nonce: [0u8; 32],
            work_logits: [0u8; 32],
            sig: vec![0u8; tnet_core::keys::SIG_LEN],
        };
        let vid = v03::vouch_id_v03(&v).unwrap();
        b.body.vouches.push(v03::VouchEntryV03::Full(v));
        b.header.vouches_count = 1;
        b.header.vouches_root = v03::merkle_root(&[vid]);
        let line = face_line(&b);
        match parse_line(&line, 3, &anchor()) {
            Parsed::Unverifiable(u) => assert!(u.reason.contains("vouch"), "{u:?}"),
            _ => panic!("nonempty vouches must be flagged"),
        }
    }

    /// Genesis row: hash == anchor, prev zeros, embedded empty-state root must
    /// equal the native default state root.
    #[test]
    fn v03_genesis_row_checks() {
        let g = BlockV03 {
            header: v03::genesis_header(),
            body: empty_body(),
        };
        let line = face_line(&g);
        match parse_line(&line, 1, &anchor()) {
            Parsed::Row(r) => {
                assert_eq!(r.height, 0);
                assert_eq!(r.cb_m + r.cb_s, 0, "h=0 has no coinbase");
                assert_eq!(r.block_hash, ANCHOR_HEX, "anchor KAT (contract #8)");
            }
            _ => panic!("genesis row must parse"),
        }
        // tampered state_root -> unverifiable (row keeps its correct ledger
        // hash so the flow reaches the state_root comparison)
        let mut bad = g;
        bad.header.state_root = Some([7u8; 32]);
        let face = v03::encode_block_v03(&bad).unwrap(); // codec checks counts, not roots
        let bad_hash = v03::hash_str(&v03::block_hash_v03(&bad).unwrap());
        let line2 = format!("{{\"hash\":\"{bad_hash}\",\"face\":\"{}\"}}", hex(&face));
        match parse_line(&line2, 2, &anchor()) {
            Parsed::Unverifiable(u) => assert!(u.reason.contains("state_root"), "{u:?}"),
            _ => panic!("tampered genesis state_root must be flagged"),
        }
    }

    /// Pinned genesis anchor (contract #8).
    #[test]
    fn genesis_anchor_kat() {
        assert_eq!(v03::hash_str(&anchor()), ANCHOR_HEX);
    }

    /// v0.3 difficulty convention: work = 1 << bits, guard against shift panic.
    #[test]
    fn work_is_one_shifted_bits() {
        assert_eq!(work_of(4), "16");
        assert_eq!(work_of(0), "1");
        assert_eq!(work_of(16), "65536");
        assert_eq!(work_of(64), "—");
        assert_eq!(work_of(200), "—");
    }

    /// The conservation replay fails loudly on a broken identity (never swallows).
    #[test]
    fn conservation_fails_closed_on_corrupt_identity() {
        let (blocks, _) = three_chain();
        let mut rows: Vec<Row> = blocks
            .iter()
            .enumerate()
            .map(|(i, b)| match parse_line(&face_line(b), i + 1, &anchor()) {
                Parsed::Row(r) => r,
                _ => panic!("must parse"),
            })
            .collect();
        // simulate a diverged miner total: credited != emission must Err
        rows[0].cb_m += 1; // display row only — the replay recomputes from height
        v03_conservation(&rows).unwrap();
        let mut st = StateV03::default();
        for r in &rows {
            st.advance_block_v03(r.height, r.miner_addr.unwrap(), &[], 0, &[])
                .unwrap();
        }
        st.coinbase_miner_total += 1; // corrupt
        assert!(
            st.escrow_conservation_v03().is_err(),
            "broken identity must Err"
        );
    }

    // ---------------- VLDG dispatch pins ----------------

    /// Drive the JSONL walk over in-memory text (the same per-line loop
    /// main() runs) and render — the twin leg of the differential pin.
    fn scan_jsonl(text: &str, anchor: &[u8; 32]) -> (Vec<Row>, String) {
        let mut rows = Vec::new();
        let mut unver = Vec::new();
        for (i, line) in text.lines().enumerate() {
            match parse_line(line, i + 1, anchor) {
                Parsed::Row(r) => rows.push(r),
                Parsed::Unverifiable(u) => unver.push(u),
                Parsed::Skip => {}
            }
        }
        let mut stats = aggregate(&rows);
        stats.container = Container::Jsonl;
        let html = render(&stats, &rows, &unver, anchor, None, "en");
        (rows, html)
    }

    /// Drive the VLDG walk and render — the other twin leg.
    fn scan_vldg(vldg: &[u8], anchor: &[u8; 32]) -> (Vec<Row>, String) {
        let mut rows = Vec::new();
        let mut unver = Vec::new();
        walk_vldg(vldg, &mut rows, &mut unver, anchor).unwrap();
        let mut stats = aggregate(&rows);
        stats.container = Container::Vldg;
        let html = render(&stats, &rows, &unver, anchor, None, "en");
        (rows, html)
    }

    /// Controlled-twin differential pin: build ONE small v0.3 chain, encode
    /// the SAME record sequence both ways (never two independent
    /// generations), and require identical rows and a byte-identical HTML
    /// snapshot — the ledger container is invisible to the rendered face.
    /// The stdout container labels differ by design (the container is
    /// named on stdout only).
    #[test]
    fn vldg_and_jsonl_twins_render_identical_html() {
        let a = anchor();
        let mut blocks = Vec::new();
        let mut prev = a;
        for (i, h) in [1u64, 2, 3].iter().enumerate() {
            let b = mk_block(*h, prev, 1_700_000_100 + i as u64, fixed_addr(0x30 + i as u8));
            prev = v03::block_hash_v03(&b).unwrap();
            blocks.push(b);
        }
        // encode_record output CARRIES the LEDGER_MAGIC — the file is the
        // record stream itself, the first record's magic IS the file header
        // (no separate header). Casting LEDGER_MAGIC in front would corrupt
        // the walk (the second record's magic byte would be read as a
        // version field — a self-inflicted bug, caught by pin).
        let mut vldg = Vec::new();
        let mut jsonl = String::new();
        for b in &blocks {
            let face = v03::encode_block_v03(b).unwrap();
            let hash = v03::block_hash_v03(b).unwrap();
            vldg.extend_from_slice(&tnet_core::ledger_vldg::encode_record(&hash, false, &face));
            jsonl.push_str(&format!(
                "{{\"hash\":\"{}\",\"face\":\"{}\"}}\n",
                v03::hash_str(&hash),
                hex(&face)
            ));
        }
        let (rows_v, html_v) = scan_vldg(&vldg, &a);
        let (rows_j, html_j) = scan_jsonl(&jsonl, &a);
        assert_eq!(rows_v.len(), 3, "VLDG twin: all three records become rows");
        assert_eq!(rows_j.len(), 3, "JSONL twin: all three lines become rows");
        assert_eq!(
            format!("{rows_v:?}"),
            format!("{rows_j:?}"),
            "row-level parity across the twin encodings"
        );
        assert_eq!(html_v, html_j, "the twin ledgers must render one snapshot");
    }

    /// F2 pin: a corrupted record body must kill the run naming the byte
    /// offset, verbatim — never softened into an unverifiable row.
    #[test]
    fn vldg_corrupt_record_dies_at_byte_offset() {
        let a = anchor();
        let b = mk_block(1, a, 1_700_000_100, fixed_addr(0x30));
        let face = v03::encode_block_v03(&b).unwrap();
        let hash = v03::block_hash_v03(&b).unwrap();
        let mut vldg = Vec::new();
        vldg.extend_from_slice(&tnet_core::ledger_vldg::encode_record(&hash, false, &face));
        let mid = tnet_core::ledger_vldg::RECORD_FIXED + 10; // inside the face body
        vldg[mid] ^= 0xff;
        let mut rows = Vec::new();
        let mut unver = Vec::new();
        let err = walk_vldg(&vldg, &mut rows, &mut unver, &a).unwrap_err();
        assert!(
            err.starts_with("record at byte "),
            "F2 die names the byte offset: {err}"
        );
        assert!(rows.is_empty(), "no rows survive a structural refusal");
    }

    /// F3 pin: a record whose face does not decode must die with the
    /// pinned text, verbatim — the node's own ledger is
    /// authoritative; a bad face is a broken ledger, not a curiosity.
    #[test]
    fn vldg_undecodable_face_dies_verbatim() {
        let a = anchor();
        let mut vldg = Vec::new();
        let junk_face = vec![0xFFu8; 64]; // not '{', not a v0.3 wire
        vldg.extend_from_slice(
            &tnet_core::ledger_vldg::encode_record(&[7u8; 32], false, &junk_face),
        );
        let mut rows = Vec::new();
        let mut unver = Vec::new();
        let err = walk_vldg(&vldg, &mut rows, &mut unver, &a).unwrap_err();
        assert!(
            err.starts_with("record 1 (byte 0): face does not decode"),
            "F3 die verbatim: {err}"
        );
        assert!(unver.is_empty(), "F3 is structural, not an unverifiable row");
    }

    /// Acceptance on a REAL node ledger: the invoking script spawns a
    /// solo ordering node, drives it, TERM's it, and sets SCAN_VLDG to the
    /// produced `genesis_ledger.vldg`. The record sequence is decoded ONCE
    /// and re-encoded both ways (the controlled-twin discipline), and both
    /// containers must render identical rows and a byte-identical HTML
    /// snapshot. #[ignore]: needs the live node artifact — run standalone:
    ///   SCAN_VLDG=<path> cargo test -p vidi-scan -- real_ledger --ignored --nocapture
    #[test]
    #[ignore]
    fn vldg_real_ledger_renders_as_both_containers() {
        let path =
            std::env::var("SCAN_VLDG").expect("set SCAN_VLDG to a genesis_ledger.vldg");
        let raw = std::fs::read(&path).unwrap();
        assert!(
            raw.starts_with(&tnet_core::ledger_vldg::LEDGER_MAGIC),
            "{path}: not a VLDG ledger"
        );
        let mut vldg = Vec::new();
        let mut jsonl = String::new();
        let mut off = 0usize;
        while off < raw.len() {
            let (rec, used) = tnet_core::ledger_vldg::decode_record(&raw[off..]).unwrap();
            // full-record ledger face: a head-only record would lose its flag
            // through encode_record (the pruned face is a different batch)
            assert!(!rec.head_only, "record {off}: head-only (pruned chain)");
            vldg.extend_from_slice(&tnet_core::ledger_vldg::encode_record(
                &rec.hash,
                rec.gpu,
                &rec.face,
            ));
            jsonl.push_str(&format!(
                "{{\"hash\":\"{}\",\"face\":\"{}\"}}\n",
                v03::hash_str(&rec.hash),
                hex(&rec.face)
            ));
            off += used;
        }
        let a = anchor();
        let (rows_v, html_v) = scan_vldg(&vldg, &a);
        let (rows_j, html_j) = scan_jsonl(&jsonl, &a);
        assert!(!rows_v.is_empty(), "the real ledger must carry blocks");
        assert_eq!(rows_v.len(), rows_j.len());
        assert_eq!(format!("{rows_v:?}"), format!("{rows_j:?}"), "row parity");
        assert_eq!(html_v, html_j, "twin HTML must be byte-identical");
        println!(
            "REAL LEDGER: {} records -> identical twins, html {} B",
            rows_v.len(),
            html_v.len()
        );
    }

    /// The head_only contract pin FLIPPED — the
    /// pruned-chain record now RENDERS (the earlier refusal retires). The
    /// display row carries everything the header answers; the gov column is
    /// honestly absent (no body, no txs to count), and the HTML face renders
    /// the row like any other v0.3 row.
    #[test]
    fn vldg_head_only_record_renders() {
        let a = anchor();
        let b = mk_block(1, a, 1_700_000_100, fixed_addr(0x30));
        let hface = v03::encode_header_v03(&b.header).unwrap();
        let hash = v03::block_hash_v03(&b).unwrap();
        let vldg = tnet_core::ledger_vldg::encode_record_head_only(&hash, false, &hface);
        let (rows, html) = scan_vldg(&vldg, &a);
        assert_eq!(rows.len(), 1, "head-only record renders exactly one row");
        let r = &rows[0];
        assert_eq!(r.height, 1);
        assert_eq!(r.ts, b.header.ts);
        assert_eq!(r.miner_addr, Some(fixed_addr(0x30)));
        assert_eq!(r.gov, None, "gov is honestly absent without a body");
        assert_eq!(
            r.block_hash,
            v03::hash_str(&hash),
            "the record's self-verified hash IS the block hash"
        );
        assert_eq!(r.anchor_ok, Some(true), "h=1 chains to the anchor");
        // the HTML face shows the miner SHORT form (roster display contract),
        // so the row's presence is asserted against the same form
        assert!(
            html.contains(&short(&v03::addr_str(&fixed_addr(0x30)))),
            "the head-only row is on the HTML face"
        );
    }

    /// Pruned-face acceptance: a REAL
    /// node ledger (SCAN_VLDG, spawned+driven by the invoking script) is
    /// decoded once, and its FIRST HALF is re-encoded as head-only records
    /// (the compaction shape — real headers, not fabricated bytes),
    /// tail kept full. scan must render the pruned-face ledger (rows intact,
    /// gov honestly absent on the head-only segment — this chain has
    /// governance inactive, so the full rows read None too and the gov
    /// column cannot discriminate here: noted, the structural parity is the
    /// assertion). The pruned-face twin is ALSO written to SCAN_OUT for the
    /// orchestrator to feed vidi-index, which must refuse it with the
    /// directional text (the two faces of form ①). #[ignore]: needs the live
    /// node artifact.
    #[test]
    #[ignore]
    fn head_only_real_ledger_two_face_acceptance() {
        let path = std::env::var("SCAN_VLDG").expect("set SCAN_VLDG to a genesis_ledger.vldg");
        let raw = std::fs::read(&path).unwrap();
        let a = anchor();
        let mut recs = Vec::new();
        let mut off = 0usize;
        while off < raw.len() {
            let (rec, used) = tnet_core::ledger_vldg::decode_record(&raw[off..]).unwrap();
            assert!(!rec.head_only, "source must be a full ledger");
            recs.push(rec);
            off += used;
        }
        assert!(recs.len() >= 4, "a meaningful pruned-face twin needs a chain");
        let cut = recs.len() / 2;
        let mut pruned = Vec::new();
        for (i, rec) in recs.iter().enumerate() {
            if i < cut {
                // the compaction transform: full block face -> bare
                // header face. decode_header_v03 wants the STANDALONE header
                // face (encode_header_v03 output, no varint prefix) — feeding
                // it the block wire fails, which is exactly why the transform
                // must round-trip through decode_block_v03 first.
                let blk = v03::decode_block_v03(&rec.face).unwrap();
                let hface = v03::encode_header_v03(&blk.header).unwrap();
                pruned.extend_from_slice(&tnet_core::ledger_vldg::encode_record_head_only(
                    &rec.hash,
                    rec.gpu,
                    &hface,
                ));
            } else {
                pruned.extend_from_slice(&tnet_core::ledger_vldg::encode_record(
                    &rec.hash,
                    rec.gpu,
                    &rec.face,
                ));
            }
        }
        let (rows_p, html_p) = scan_vldg(&pruned, &a);
        assert_eq!(
            rows_p.len(),
            recs.len(),
            "every record renders, head-only or full"
        );
        for r in rows_p.iter().take(cut) {
            assert_eq!(r.gov, None, "head-only rows carry no gov count");
            assert!(!r.block_hash.is_empty(), "self-verified hash present");
        }
        assert!(!html_p.is_empty());
        println!(
            "PRUNED FACE: {} records ({} head-only) -> rendered, html {} B",
            recs.len(),
            cut,
            html_p.len()
        );
        // face ② artifact for the orchestrator: vidi-index must refuse this
        // ledger with the directional text
        let out_dir = std::env::var("SCAN_OUT").unwrap_or_else(|_| {
            std::env::var("TEMP").unwrap_or_else(|_| ".".into())
        });
        let twin = std::path::Path::new(&out_dir).join("pruned-twin.vldg");
        std::fs::write(&twin, &pruned).unwrap();
        println!("PRUNED TWIN written: {}", twin.display());
    }

    // ---------------- objective miner leaderboard ----------------

    /// The leaderboard is ledger-derived objective data only: block counts,
    /// the first/last height a miner produced, the GPU-flagged block count,
    /// and an activity window. Nothing is a judgment score.
    #[test]
    fn leaderboard_counts_span_and_gpu_are_objective() {
        let m7 = REWARD_ATOMS / 10 * 7;
        let s3 = REWARD_ATOMS / 10 * 3;
        let rows = vec![
            row(1, 4, "aa", m7, s3, true),
            row(2, 4, "aa", m7, s3, false),
            row(3, 4, "aa", m7, s3, true),
            row(4, 4, "bb", m7, s3, false),
        ];
        let s = aggregate(&rows);
        assert_eq!(s.miners.len(), 2);
        let aa = &s.miners[0];
        assert_eq!(aa.miner, "aa");
        assert_eq!(aa.blocks, 3);
        assert_eq!(aa.first_h, 1);
        assert_eq!(aa.last_h, 3);
        assert_eq!(aa.last_ts, 1_700_000_180, "last block time is the recency");
        assert_eq!(aa.gpu_blocks, 2, "GPU bit is a pure passthrough count");
        // chain max = 4, window 100 ⇒ every block is inside the window
        assert_eq!(aa.blocks_recent, 3);
        let bb = &s.miners[1];
        assert_eq!((bb.miner.as_str(), bb.blocks, bb.gpu_blocks), ("bb", 1, 0));
    }

    /// The activity window counts only blocks inside the chain's trailing
    /// ROSTER_RECENT_WINDOW heights — and it is a window, not an uptime rate.
    #[test]
    fn leaderboard_activity_window_is_the_trailing_hundred_heights() {
        let m7 = REWARD_ATOMS / 10 * 7;
        let s3 = REWARD_ATOMS / 10 * 3;
        let rows = vec![
            row(1, 4, "aa", m7, s3, false),
            row(150, 4, "aa", m7, s3, false),
            row(200, 4, "bb", m7, s3, false),
        ];
        let s = aggregate(&rows);
        // max height 200 ⇒ cut 100 ⇒ only h=150 and h=200 are "recent"
        let aa = s.miners.iter().find(|m| m.miner == "aa").unwrap();
        assert_eq!(aa.blocks, 2);
        assert_eq!(aa.blocks_recent, 1, "h=1 is outside the window, h=150 inside");
        let bb = s.miners.iter().find(|m| m.miner == "bb").unwrap();
        assert_eq!(bb.blocks_recent, 1);
    }

    /// v0.3 GPU bit = VLDG record flags bit0 (decided in the 2026-11-28 review):
    /// the walk carries it onto the row and the roster counts it, both
    /// values exercised (bit0=1 and bit0=0).
    #[test]
    fn v03_gpu_bit_flows_from_the_ledger_record() {
        let a = anchor();
        let specs = [(1u64, 0x30u8, true), (2u64, 0x31u8, false)];
        let mut blocks = Vec::new();
        let mut prev = a;
        for (h, addr_tag, gpu) in specs {
            let b = mk_block(h, prev, 1_700_000_100 + h, fixed_addr(addr_tag));
            prev = v03::block_hash_v03(&b).unwrap();
            blocks.push((b, gpu));
        }
        let mut vldg = Vec::new();
        for (b, gpu) in &blocks {
            let face = v03::encode_block_v03(b).unwrap();
            let hash = v03::block_hash_v03(b).unwrap();
            vldg.extend_from_slice(&tnet_core::ledger_vldg::encode_record(&hash, *gpu, &face));
        }
        let (rows, _html) = scan_vldg(&vldg, &a);
        assert_eq!(rows.len(), 2);
        assert!(rows[0].gpu_verified, "bit0=1 must land on the row");
        assert!(!rows[1].gpu_verified, "bit0=0 must land as false");

        let s = aggregate(&rows);
        assert_eq!(s.miners.len(), 2);
        let g0 = v03::addr_str(&fixed_addr(0x30));
        let g1 = v03::addr_str(&fixed_addr(0x31));
        let m0 = s.miners.iter().find(|m| m.miner == g0).expect("miner 0x30");
        let m1 = s.miners.iter().find(|m| m.miner == g1).expect("miner 0x31");
        assert_eq!((m0.blocks, m0.gpu_blocks), (1, 1));
        assert_eq!((m1.blocks, m1.gpu_blocks), (1, 0));
    }
}

/// The cold-start alive window (B-prune hotfix): the scanner-side
/// transport's parity pins against the ONE pure implementation
/// (`v03::seal_vote_alive_set`) — the same predicate the node's tail-cache
/// scan and the auditor's replay mirror consume.
#[cfg(test)]
mod alive_window_tests {
    use super::*;
    use std::collections::BTreeSet;
    use tnet_core::v03::{seal_vote_alive_set, SealVoteV03, SEAL_VOTE_ALIVE_WINDOW, VERIFY_DRAW_HEIGHT};

    /// A synthetic signer identity: the pure `addr_bytes_of_pk` rule over a
    /// fixed pk vector (the predicate hashes the pk; it never validates it).
    fn addr(tag: u8) -> [u8; 33] {
        v03::addr_bytes_of_pk(&[tag; 37])
    }

    /// A zero-field vote face cast by leg `tag` at `height`.
    fn vote(tag: u8, height: u64, ok: bool) -> SealVoteV03 {
        SealVoteV03 {
            pk: vec![tag; 37],
            seed: [0u8; 32],
            nonce: 0,
            height,
            miner: [0u8; 33],
            ok,
            toks: [0; 4],
            logits_digest: [0u8; 32],
            pow_digest: [0u8; 32],
            prompt_sha: [0u8; 32],
            extras: vec![],
            duration_ms: 0,
            sig: vec![],
        }
    }

    const DEAD_LEG: u8 = 7;

    /// The block at `h` carries a deterministic, height-dependent vote set:
    /// three rotating ok voters, a carried rejection (never service
    /// evidence), and one leg that stops voting at `dead_after` — the dead
    /// leg the draw regime must cull.
    fn votes_at(h: u64, dead_after: u64) -> Vec<SealVoteV03> {
        let mut v = vec![
            vote((h % 5) as u8, h, true),
            vote(((h + 2) % 5) as u8, h, true),
            vote(((h + 3) % 5) as u8, h, true),
            vote(6, h, false),
        ];
        if h < dead_after {
            v.push(vote(DEAD_LEG, h, true));
        }
        v
    }

    fn chain(lo: u64, hi: u64, dead_after: u64) -> Vec<BlockV03> {
        (lo..=hi).map(|h| alive_face(h, &votes_at(h, dead_after))).collect()
    }

    fn fed(blocks: &[BlockV03]) -> SealVoteAliveWindow {
        let mut w = SealVoteAliveWindow::default();
        for b in blocks {
            w.push(b.header.height, &b.body.seal_votes);
        }
        w
    }

    /// Parity premise 1: the per-block fold equals the pure function taken
    /// over the whole window, at EVERY height of a contiguous chain — the
    /// window is exactly the blocks with heights in [h-K, h) and nothing
    /// else (lower edge h.saturating_sub(K), the node's own).
    #[test]
    fn window_equals_the_pure_function_at_every_height() {
        let blocks = chain(1, 3 * SEAL_VOTE_ALIVE_WINDOW + 7, u64::MAX);
        let mut w = SealVoteAliveWindow::default();
        // every block below the read height is committed already
        let mut next = 0usize;
        for h in 1..=(3 * SEAL_VOTE_ALIVE_WINDOW + 8) {
            while next < blocks.len() && blocks[next].header.height < h {
                w.push(blocks[next].header.height, &blocks[next].body.seal_votes);
                next += 1;
            }
            let whole = seal_vote_alive_set(blocks.iter(), h);
            let folded = w.alive_at(h, true).expect("contiguous chain covers the window");
            assert_eq!(folded, Some(whole), "h={h}");
        }
    }

    /// Parity premise 2: below the draw pin the read answers `None` — never
    /// `Some(empty)` — and leaves the window untouched.
    #[test]
    fn below_the_draw_pin_the_read_is_none_and_leaves_the_window_untouched() {
        let pin = VERIFY_DRAW_HEIGHT.expect("the shipped draw pin");
        let w0 = fed(&chain(1, 300, u64::MAX));
        let mut w = fed(&chain(1, 300, u64::MAX));
        assert!(!v03::verify_draw_active_at(300), "300 is below the pin {pin}");
        assert_eq!(w.alive_at(300, v03::verify_draw_active_at(300)).unwrap(), None);
        assert_eq!(w.queue.len(), w0.queue.len(), "no block is retired below the pin");
        assert_eq!(w.counts.len(), w0.counts.len());
    }

    /// Parity premise 3: a window the replay cannot fully cover is a typed
    /// refusal (the honest halt) — never a silently shrunken or empty set
    /// (an empty set would cull the whole candidate pool).
    #[test]
    fn a_missing_or_repeated_height_is_a_typed_halt_not_an_empty_set() {
        // a gap inside the window
        let gapped: Vec<BlockV03> = chain(1, 300, u64::MAX)
            .into_iter()
            .filter(|b| b.header.height != 250)
            .collect();
        let mut w = fed(&gapped);
        let err = w.alive_at(300, true).expect_err("a gap inside the window must refuse");
        assert!(err.contains("not fully covered"), "{err}");

        // a repeated height: remembered at the commit point, refused at the
        // first draw-regime read
        let mut w = SealVoteAliveWindow::default();
        let blocks = chain(1, 300, u64::MAX);
        for b in &blocks {
            w.push(b.header.height, &b.body.seal_votes);
            if b.header.height == 10 {
                w.push(10, &b.body.seal_votes);
            }
        }
        let err = w.alive_at(300, true).expect_err("a repeated height must refuse");
        assert!(err.contains("out of strict height order"), "{err}");
    }

    /// A block that arrives out of order below the pin adds NO failure face
    /// there: the pre-pin replay keeps exactly the behaviour it shipped with.
    #[test]
    fn an_out_of_order_block_below_the_pin_never_fails_the_replay() {
        let mut w = SealVoteAliveWindow::default();
        let blocks = chain(1, 200, u64::MAX);
        for b in &blocks {
            w.push(b.header.height, &b.body.seal_votes);
            if b.header.height == 50 {
                w.push(50, &b.body.seal_votes);
            }
        }
        for h in [51u64, 150, 201] {
            assert_eq!(w.alive_at(h, v03::verify_draw_active_at(h)).unwrap(), None);
        }
    }

    /// Below the draw pin the transition consumes `None`, so the replayed
    /// duty state is identical to the legacy (six-argument) call at every
    /// height — the pre-pin faces stay byte-identical.
    #[test]
    fn pre_pin_transition_is_identical_to_the_legacy_call() {
        let blocks = chain(1, 400, u64::MAX);
        let mut w = SealVoteAliveWindow::default();
        let mut st = StateV03::default();
        let mut legacy = StateV03::default();
        for b in &blocks {
            let h = b.header.height;
            let alive = w.alive_at(h, v03::verify_draw_active_at(h)).expect("below the pin");
            assert_eq!(alive, None);
            let duty = BlockDuty {
                prev_hash: b.header.prev,
                vouches: &[],
                served: &[],
                seal_votes: &b.body.seal_votes,
            };
            st.advance_block_v03_duty(h, b.header.miner, &[], 0, &[], &duty, alive.as_ref())
                .expect("pre-pin transition");
            legacy
                .advance_block_v03_duty(h, b.header.miner, &[], 0, &[], &duty, None)
                .expect("legacy pre-pin transition");
            w.push(h, &b.body.seal_votes);
            assert_eq!(st, legacy, "pre-pin state diverged at h={h}");
        }
    }

    /// Past the draw pin the set the scanner derives equals the auditor's
    /// replay mirror — `seal_vote_alive_set` over the last K committed rows
    /// — at every height, the dead leg is culled, and the duty faces fed
    /// either set are identical.
    #[test]
    fn post_pin_set_and_duty_face_equal_the_auditor_mirror() {
        let pin = VERIFY_DRAW_HEIGHT.expect("the shipped draw pin");
        let k = SEAL_VOTE_ALIVE_WINDOW;
        let dead_after = pin - 40;
        // the window is fed from well below the pin so every draw-regime
        // read has its full [h-K, h) coverage
        let rows = chain(pin - 3 * k, pin + 2 * k, dead_after);
        let mut w = SealVoteAliveWindow::default();
        let locked = |st: &mut StateV03| {
            for tag in 0u8..10 {
                st.locked.insert(addr(tag), v03::VERIFIER_MIN_LOCK);
                st.locked_since.insert(addr(tag), 0);
            }
        };
        let (mut st, mut mirror_state) = (StateV03::default(), StateV03::default());
        locked(&mut st);
        locked(&mut mirror_state);
        let mut saw_dead_before = false;
        let mut saw_culled_after = false;
        for (i, b) in rows.iter().enumerate() {
            let h = b.header.height;
            let draw_active = v03::verify_draw_active_at(h);
            let alive = w.alive_at(h, draw_active).expect("contiguous rows cover the window");
            if h >= pin {
                assert!(draw_active, "the draw regime is active at h={h}");
                // the auditor's expression over the rows built so far
                let mirror: BTreeSet<[u8; 33]> =
                    seal_vote_alive_set(rows[i.saturating_sub(k as usize)..i].iter(), h);
                assert_eq!(alive.as_ref(), Some(&mirror), "h={h}");
                let duty = BlockDuty {
                    prev_hash: b.header.prev,
                    vouches: &[],
                    served: &[],
                    seal_votes: &b.body.seal_votes,
                };
                let rx = st.advance_block_v03_duty(h, b.header.miner, &[], 0, &[], &duty, alive.as_ref());
                let ry = mirror_state.advance_block_v03_duty(h, b.header.miner, &[], 0, &[], &duty, Some(&mirror));
                assert_eq!(rx, ry, "h={h}");
                assert_eq!(st, mirror_state, "duty face diverged at h={h}");
                if mirror.contains(&addr(DEAD_LEG)) {
                    saw_dead_before = true;
                } else {
                    saw_culled_after = true;
                }
            }
            w.push(h, &b.body.seal_votes);
        }
        assert!(saw_dead_before, "the dead leg is alive while it still votes");
        assert!(saw_culled_after, "the dead leg is culled once its votes leave the window");
    }
}
