//! Network-face strings (vidi-scan).
//!
//! One canonical English page template per face (`page.html`,
//! `blocks-page.html`) plus this single baked-in string table. The site is
//! English-only: there is no second language, no external dictionary file,
//! no per-language faces — every visible string lives in the `EN` table
//! below, and the chrome (top nav, footer columns) is built here so the
//! network face carries the site-wide vocabulary already in service on
//! www.vidichain.com. A missing key panics: the render fails loudly, a
//! half-filled face never ships.
//!
//! Placeholder syntax is `{name}` where `name` is `[A-Za-z0-9_]+`. Substitution
//! is single-pass: inserted values are never re-scanned, so a produced value
//! may itself contain produced text. CSS braces (`{ color: red }`) never match
//! the identifier rule and pass through untouched.
// Copyright 2026 The VIDI Project Authors
// SPDX-License-Identifier: Apache-2.0
// Licensed under the Apache License, Version 2.0 — see the LICENSE file
// shipped alongside this crate. You may not use this file except in
// compliance with the License.
use std::collections::HashMap;
use std::sync::OnceLock;

const MAIN: &str = "https://www.vidichain.com/";

/// The one English string table, baked into the binary. Entry order follows
/// the retired external dictionary for reviewability; lookup is by key.
const EN: &[(&str, &str)] = &[
    ("html_lang", "en"),
    ("strap1", "Public record"),
    ("strap2", "Every figure is a measured on-chain fact"),
    ("nav_home", "Home"),
    ("nav_story", "Story"),
    ("nav_why", "Why"),
    ("nav_verify", "Verify"),
    ("nav_params", "Params"),
    ("nav_token", "Token"),
    ("nav_paper", "Paper"),
    ("nav_words", "Words"),
    ("nav_network", "Network"),
    ("nav_pool", "Pool"),
    ("nav_lab", "Lab"),
    ("nav_aria", "Primary navigation"),
    ("foot_learn", "Learn"),
    ("foot_use", "Use"),
    ("foot_network", "Network"),
    ("foot_launch", "Launch"),
    ("f_story", "Story"),
    ("f_why", "Why VIDI"),
    ("f_white", "Whitepaper"),
    ("f_verify", "Verification"),
    ("f_words", "Words"),
    ("f_start", "Start mining"),
    ("f_token", "Token &amp; mining"),
    ("f_params", "Parameters"),
    ("f_downloads", "Downloads"),
    ("f_explorer", "Explorer"),
    ("f_conf", "Conformance"),
    ("f_pool", "Pool"),
    ("f_stats", "Stats"),
    ("f_launch", "Launch schedule"),
    ("f_packs", "Model packs"),
    ("foot_aria", "Site footer"),
    ("i_title", "VIDI mainnet scan"),
    ("i_h1", "VIDI mainnet — public scan"),
    ("i_sub", "Static zero-JS snapshot. Every figure is a measured on-chain fact. Ledger format: {kind}. Snapshot rendered: {at} UTC. Zero premine. 70% miners / 30% stakers / 0% developers."),
    ("i_blocks_link", "Block explorer"),
    ("i_rows_link", "export rows (JSONL)"),
    ("i_raw_link", "raw ledger (VLDG)"),
    ("i_files_note", "— the exact files this snapshot face was rendered from."),
    ("i_card_height", "chain height ({blocks} blocks exported)"),
    ("i_card_supply", "total supply, VIDI"),
    ("i_card_miners", "distinct miners"),
    ("i_card_bits", "current difficulty bits"),
    ("i_gpu_sub", "blocks GPU-verified ({a}/{b})"),
    ("i_gpu_sub_none", "GPU-verified share — no export rows yet"),
    ("i_gpu_none", "n/a"),
    ("i_sn_v03", "supply = cumulative v0.3 emission Σ coinbase_for(h) over the {n} verifiable face rows ({m} VIDI miner share, {s} VIDI stake share)"),
    ("i_sn_v02_suffix", " + {v} VIDI from legacy v0.2 rows"),
    ("i_sn_legacy", "supply = sum of the per-block coinbase values in the export"),
    ("i_curve_h", "Network pace — block interval · difficulty · last {n} blocks"),
    ("i_curve_note", "Solid line = seconds between consecutive blocks; dashed = the difficulty step. The target currently sits at the v1 floor (difficulty bits below 4: every candidate forward passes the hex-prefix check), so the interval mirrors the fastest miner's single forward-pass latency, not total network effort — bit-granularity retargeting takes over at h=1000. Hover a dot for the block height."),
    ("i_audit_h", "Fair-launch audit"),
    ("i_th_property", "Property"),
    ("i_th_measured", "Measured"),
    ("i_a_reward", "Reward per block"),
    ("i_a_split", "Split miners / stake"),
    ("i_a_split_val", "{m} / {s} VIDI — 70% / 30%, 0% developers"),
    ("i_a_viol", "Split violations across all {n} blocks"),
    ("i_a_cov", "Chain coverage"),
    ("i_a_pre", "Premine"),
    ("i_rw_v02", "{x} VIDI fixed (v0.2 legacy rows)"),
    ("i_rw_v03", "per-height emission (v0.3, option E): block 1 pays full {r0} VIDI, flat for 90 days, then a 13-year linear decay to a {tail} VIDI tail"),
    ("i_gn_v03", "v0.3 heights 1..={h} — {g} gaps, {d} duplicate heights, {u} unverifiable rows excluded"),
    ("i_gn_v02_suffix", "; legacy v0.2 rows appended as exported (no gap audit)"),
    ("i_gn_legacy", "legacy v0.2 export — rows audited as exported"),
    ("i_pm_v03", "0 — no genesis allocation; block 1 anchors to genesis header {h}… ({state})"),
    ("i_pm_legacy", "0 — height 1 pays the standard reward, no genesis allocation"),
    ("i_anchor_ok", "verified"),
    ("i_anchor_bad", "MISMATCH"),
    ("i_anchor_na", "not checkable (no height-1 row)"),
    ("i_audit_note", "The split is checked per block against the protocol constants; the audit fails loudly on any deviation. v0.3: coinbase is derived from height, replayed through the escrow projection and checked against the emission schedule fail-closed. Signature, seal and tx-level replay verification live in vidi-verify, not here. The Vouch column shows the carried COUNT only (vouched / unvouched, from vouches_count at activated heights) — scan verifies NO vouch signatures; that face is vidi-verify (replay) and vidi-index (registry-checked ingest). The Gov column is likewise an OBSERVATION face: the per-block count of governance transactions at activated heights; the acceptance authority for every transaction is the node, not this snapshot."),
    ("i_bits_h", "Difficulty history (latest 30)"),
    ("i_th_height", "Height"),
    ("i_th_time", "Time (UTC)"),
    ("i_th_bits", "Bits"),
    ("i_th_work", "Work"),
    ("i_th_rule", "Rule"),
    ("i_bits_note", "Difficulty rule: work = 1 << bits (bit-granular target). Legacy v0.2 chains switch to retarget v2 at height {h}; v0.3 applies the v2 rule from genesis."),
    ("i_roster_h", "Miner leaderboard (top 10 by blocks)"),
    ("i_th_miner", "Miner"),
    ("i_th_blocks", "Blocks"),
    ("i_th_share", "Share"),
    ("i_th_first_h", "First h"),
    ("i_th_last_h", "Last h"),
    ("i_th_last_block", "Last block (UTC)"),
    ("i_th_last_w", "Last {w} h"),
    ("i_th_gpu_blocks", "GPU-verified blocks"),
    ("i_roster_note", "Objective ledger-derived metrics only: block counts, the first and last height a miner produced, blocks inside the chain's last {w} heights (an activity window, NOT an uptime measure — the ledger carries no presence signal), and blocks whose acceptance carried the GPU bit (v0.2: export field; v0.3: VLDG record flag bit0; a line-JSON v0.3 export has no such bit and shows 0). Recompute latency is not derivable from the ledger and is left untested — scan does not invent it."),
    ("i_chain_h", "Block network — the last {n} blocks"),
    ("i_chain_note_pre", "One node per block, oldest to newest: the chain only grows. Filled nodes carry the GPU-verified acceptance bit; hover a node for its facts. The full per-block record lives on"),
    ("i_chain_note_link", "the block explorer"),
    ("i_chain_aria", "Block network: one node per block, oldest to newest, filled nodes GPU-verified"),
    ("i_node_title", "height {h} · {t} UTC · miner {m}… · hash {x} · {g}"),
    ("i_gpu_verified", "GPU-verified"),
    ("i_verified", "verified"),
    ("i_next", "next"),
    ("i_unverif_h", "Unverifiable rows (excluded from all aggregates)"),
    ("i_th_line", "Line"),
    ("i_th_source", "Source"),
    ("i_th_reason", "Reason"),
    ("i_unverif_note", "Fee and vouch surfaces are fail-closed to zero until the Forks table activates them; blocks carrying them cannot be verified by this snapshot and are listed with the ledger version they came from."),
    ("i_pool_h", "Pool snapshot (self-reported)"),
    ("i_th_value", "Value"),
    ("i_pool_reg", "Registered miners"),
    ("i_pool_committed", "Committed finders"),
    ("i_pool_window", "Window weight"),
    ("i_pool_shares", "Shares accepted"),
    ("i_pool_spot", "Spot-checks ok / fail / busy"),
    ("i_pool_rounds", "Rounds paid / delinquent / burned"),
    ("i_pool_lag", "Funding lag"),
    ("i_pool_lag_yes", "yes — a settlement is waiting on pool wallet funding"),
    ("i_pool_lag_no", "no"),
    ("i_pool_miners_h", "Pool miners (earnings face)"),
    ("i_th_shares", "Shares"),
    ("i_th_window_weight", "Window weight"),
    ("i_th_window_share", "Window share"),
    ("i_th_paid", "Paid total"),
    ("i_th_best", "Best round"),
    ("i_th_spot", "Spot strikes"),
    ("i_th_fwd", "Fwd strikes"),
    ("i_th_status", "Status"),
    ("i_pool_banned", "banned"),
    ("i_pool_active", "active"),
    ("i_pool_note", "Pool figures are the pool's own accounting as captured at snapshot time (self-reported, not chain-verified — the payouts themselves are ordinary on-chain sends). Addresses show the short form; \"best round\" is the largest single settlement the miner has actually received."),
    ("b_title", "VIDI mainnet — block explorer"),
    ("b_strap2", "Every block, re-runnable byte for byte"),
    ("b_h1", "VIDI mainnet — block explorer"),
    ("b_sub", "Static zero-JS face: the latest {shown} blocks with every header field the ledger export carries, one disclosure per block. Chain tip: <b>{tip}</b>. Rendered: {at} UTC. Zero premine. 70% miners / 30% stakers / 0% developers."),
    ("b_summary", "Snapshot summary:"),
    ("b_mainnet", "Mainnet face:"),
    ("b_mainnet_state", "not launched yet"),
    ("b_mainnet_live", "live"),
    ("b_api", "Live query API:"),
    ("b_rows", "Export rows:"),
    ("b_raw", "Raw ledger:"),
    ("b_all_h", "All blocks — detail table"),
    ("b_all_note", "Every block in the window, one row each; the disclosure cards below carry the full per-block detail."),
    ("b_th_hash", "Hash"),
    ("b_th_coinbase_ms", "Coinbase (m/s)"),
    ("b_th_tx", "Tx"),
    ("b_th_seals", "Seals"),
    ("b_th_gpu", "GPU"),
    ("b_yes", "yes"),
    ("b_d_height", "Height"),
    ("b_d_time", "Time (UTC)"),
    ("b_d_parent", "Parent hash"),
    ("b_d_diff", "Difficulty"),
    ("b_d_miner", "Miner"),
    ("b_d_cb", "Coinbase (miner / stake)"),
    ("b_d_fee", "Fee burned"),
    ("b_d_body", "Body counts"),
    ("b_d_roots", "Body roots (tx / seals / vouches)"),
    ("b_d_unit", "Work unit"),
    ("b_d_gpu", "GPU-verified"),
    ("b_d_gpu_yes", "yes (the acceptance carried the GPU recompute bit)"),
    ("b_d_gpu_no", "no"),
    ("b_summary_fmt", "{h} · {hash} · {t} UTC · {tx} tx · {seals} {seal} · {gpu}"),
    ("b_seal_one", "seal"),
    ("b_seal_many", "seals"),
    ("b_gpu_ok", "gpu-verified"),
    ("b_older", "Older blocks: this face carries a fixed window of recent blocks; any height is queryable over the API above (<code>/height/&lt;h&gt;</code>). Per-block escrow movements are not carried in the ledger export rows — escrow is published as an aggregate in <code>/index-api/stats</code> (<code>escrow_claimed / escrow_burned / escrow_outstanding</code>). Difficulty rule: work = 1 &lt;&lt; bits. All figures are measured ledger facts; nothing here is invented."),
];

fn table() -> &'static HashMap<&'static str, &'static str> {
    static T: OnceLock<HashMap<&'static str, &'static str>> = OnceLock::new();
    T.get_or_init(|| EN.iter().copied().collect())
}

/// Look up one string. Missing keys panic: a face must never fall back
/// silently to an empty or placeholder string (that is how broken pages ship).
pub fn s(key: &str) -> String {
    table()
        .get(key)
        .copied()
        .unwrap_or_else(|| panic!("en: no key {key}"))
        .to_string()
}

/// Single-pass `{name}` substitution. Values already produced elsewhere are
/// inserted verbatim and never re-scanned.
pub fn fill(tpl: &str, vars: &[(&str, &str)]) -> String {
    let mut out = String::with_capacity(tpl.len() + 256);
    let bytes = tpl.as_bytes();
    let mut i = 0usize;
    while i < bytes.len() {
        if bytes[i] == b'{' {
            if let Some(j) = tpl[i + 1..].find('}') {
                let name = &tpl[i + 1..i + 1 + j];
                if !name.is_empty()
                    && name
                        .bytes()
                        .all(|c| c.is_ascii_alphanumeric() || c == b'_')
                {
                    if let Some((_, v)) = vars.iter().find(|(k, _)| *k == name) {
                        out.push_str(v);
                        i = i + 1 + j + 1;
                        continue;
                    }
                }
            }
        }
        let ch = tpl[i..].chars().next().expect("valid char boundary");
        out.push(ch);
        i += ch.len_utf8();
    }
    out
}

/// `fill` for one table key with its placeholders.
pub fn tf(key: &str, vars: &[(&str, &str)]) -> String {
    fill(&s(key), vars)
}

pub fn html_lang() -> &'static str {
    "en"
}

/// No face carries a dir attribute: English is LTR, the browser default.
pub fn dir_attr() -> &'static str {
    ""
}

/// The marketing-site root (brand link target).
pub fn brand_home() -> String {
    MAIN.to_string()
}

/// The eleven top-nav <a> lines: eight internal pages by their absolute
/// marketing-site URL, then the three subdomain faces.
pub fn nav_items() -> String {
    let internal = [
        ("", "nav_home"),
        ("story.html", "nav_story"),
        ("why.html", "nav_why"),
        ("verify.html", "nav_verify"),
        ("params.html", "nav_params"),
        ("token.html", "nav_token"),
        ("whitepaper.html", "nav_paper"),
        ("wordcloud.html", "nav_words"),
    ];
    let mut out = String::new();
    for (page, key) in internal {
        out.push_str(&format!("      <a href=\"{MAIN}{page}\">{}</a>\n", s(key)));
    }
    for (base, key, cur) in [
        ("https://network.vidichain.com/", "nav_network", true),
        ("https://pool-net.vidichain.com/", "nav_pool", false),
        ("https://vidilab.vidichain.com/", "nav_lab", false),
    ] {
        if cur {
            out.push_str(&format!(
                "      <a class=\"on\" href=\"{base}\" aria-current=\"page\">{}</a>\n",
                s(key)
            ));
        } else {
            out.push_str(&format!(
                "      <a href=\"{base}\">{}</a>\n",
                s(key)
            ));
        }
    }
    out
}

/// The four footer columns with their headings and link labels.
pub fn foot_nav() -> String {
    let cols: [(&str, Vec<(String, &str)>); 4] = [
        (
            "foot_learn",
            vec![
                (format!("{MAIN}story.html"), "f_story"),
                (format!("{MAIN}why.html"), "f_why"),
                (format!("{MAIN}whitepaper.html"), "f_white"),
                (format!("{MAIN}verify.html"), "f_verify"),
                (format!("{MAIN}wordcloud.html"), "f_words"),
            ],
        ),
        (
            "foot_use",
            vec![
                (format!("{MAIN}start.html"), "f_start"),
                (format!("{MAIN}token.html"), "f_token"),
                (format!("{MAIN}params.html"), "f_params"),
                (format!("{MAIN}downloads.html"), "f_downloads"),
            ],
        ),
        (
            "foot_network",
            vec![
                ("https://network.vidichain.com/".to_string(), "f_explorer"),
                ("https://network.vidichain.com/conformance.html".to_string(), "f_conf"),
                ("https://pool-net.vidichain.com/".to_string(), "f_pool"),
                (format!("{MAIN}dashboard.html"), "f_stats"),
            ],
        ),
        (
            "foot_launch",
            vec![
                (format!("{MAIN}countdown.html"), "f_launch"),
                ("https://vidilab.vidichain.com/packs/".to_string(), "f_packs"),
                (format!("{MAIN}llms.txt"), "f_llms"),
                ("https://github.com/vidichain".to_string(), "f_github"),
                ("https://discord.gg/9efzxwZrj".to_string(), "f_discord"),
                ("https://x.com/vidichain".to_string(), "f_x"),
            ],
        ),
    ];
    let mut out = String::new();
    for (heading, links) in cols {
        out.push_str(&format!(
            "      <div class=\"foot-col\"><p class=\"foot-h\">{}</p>",
            s(heading)
        ));
        for (href, key) in links {
            let href = if key == "f_explorer" {
                "https://network.vidichain.com/".to_string()
            } else {
                href
            };
            let label = if key == "f_llms" {
                "llms.txt".to_string()
            } else if key == "f_github" {
                "GitHub".to_string()
            } else if key == "f_discord" {
                "Discord".to_string()
            } else if key == "f_x" {
                "X".to_string()
            } else {
                s(key)
            };
            out.push_str(&format!("<a href=\"{href}\">{label}</a>"));
        }
        out.push_str("</div>\n");
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_table_has_no_duplicate_keys() {
        let mut keys: Vec<_> = EN.iter().map(|(k, _)| *k).collect();
        keys.sort_unstable();
        let n = keys.len();
        keys.dedup();
        assert_eq!(keys.len(), n, "duplicate key in the EN table");
    }

    #[test]
    fn fill_is_single_pass_and_leaves_css_alone() {
        let got = fill(
            "a {x} b { color: red } {y}",
            &[("x", "{not_rescanned}"), ("y", "Y")],
        );
        assert_eq!(got, "a {not_rescanned} b { color: red } Y");
    }

    #[test]
    fn chrome_links_stay_inside_the_network_site() {
        let nav = nav_items();
        assert!(nav.contains("https://www.vidichain.com/story.html"));
        assert!(nav.contains("<a class=\"on\" href=\"https://network.vidichain.com/\""));
        assert!(!nav.contains("www.vidichain.com/en/"));
        assert!(!nav.contains("hreflang"), "no language switcher rides the nav");
        let foot = foot_nav();
        assert!(foot.contains("https://network.vidichain.com/"));
        assert!(foot.contains("https://www.vidichain.com/story.html"));
    }

    #[test]
    fn a_missing_key_is_a_loud_panic() {
        let result = std::panic::catch_unwind(|| s("no_such_key_anywhere"));
        assert!(result.is_err(), "a missing key must fail loudly");
    }
}
