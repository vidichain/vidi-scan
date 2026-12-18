# vidi-scan — block explorer snapshot for VIDI

See what happened on chain — as a static, zero-JavaScript page. `vidi-scan`
reads a ledger (the node's VLDG binary ledger, or a line-JSON chain export)
and renders one self-contained HTML file: headline stats, a **fair-launch
audit** (the 70/30/0 coinbase split checked per block against the protocol
constant), difficulty history with the retarget-v2 activation marked, an
objective miner leaderboard, and recent blocks.

Every figure on the page is a measured on-chain fact (project red line:
measured numbers only). Testnet tokens have no value.

## Usage

```sh
cargo build --release
vidi-scan genesis_ledger.vldg --out index.html   # the node's binary ledger
vidi-scan blocks.jsonl --out index.html          # a line-JSON export
vidi-scan blocks.jsonl --out index.html --pool-stats pool-stats.json   # optional self-reported pool face
vidi-scan blocks.jsonl --langs-out site/         # the English index face as site/index.html
vidi-scan blocks.jsonl --blocks-langs-out site/  # the English blocks face as site/blocks.html
```

Then open `index.html` with any static file server (or straight from disk).
The page inlines its CSS, loads no scripts, no fonts, no external assets —
it renders identically offline.

## Command-line surface

| argument | meaning |
|---|---|
| `<ledger>` (positional) | the chain ledger — the node's VLDG binary ledger or a line-JSON export; exactly one path |
| `--out <file>` | write the index face to `file` |
| `--blocks-out <file>` | write the blocks-explorer face to `file` (needs the line-JSON export rows, not the raw VLDG ledger) |
| `--langs-out <dir>` | the English-only index face, written to `<dir>/index.html` (no per-language subtrees) |
| `--blocks-langs-out <dir>` | the English-only blocks face, written to `<dir>/blocks.html` |
| `--pool-stats <file>` | optional self-reported pool face, from a captured stats reply |

Behavior pins: a flag-shaped token is refused loudly (`error: unknown flag …`,
exit 1) — never swallowed into the ledger slot; two positional paths are
refused; a missing flag value is fatal. With no face flag at all the index
face defaults to `./index.html`; asking for only `--blocks-out` side-writes
nothing.

## Multi-language faces

`--langs-out` / `--blocks-langs-out` write eight localized faces from one
ledger parse: the root file is English (canonical), the seven derived
languages (zh es pt ja ko fr ru) live in per-language directories, and the
language bar on every face links inside the network site. Every visible
string rides the `src/i18n.json` dictionary — 163 keys per language, eight
languages — validated at startup: a language missing any English key aborts
the render, so a partial dictionary can never publish a half-translated page.

## What the audit checks

- **Split conservation**: every block's `coinbase_miner` / `coinbase_stake`
  must be exactly 70% / 30% of the block's emission — v0.2 rows against the
  fixed protocol constant (`tnet_core::REWARD_ATOMS`), v0.3 rows against the
  per-height emission schedule (`tnet_core::v03::reward_at(h)`, remainder to
  stake) — the same judgment the node enforces, so the page and the chain
  cannot disagree. Any deviation is counted and shown.
- **Premine**: height 1 pays the standard reward with a zero prev-hash —
  visible directly on the page, no genesis allocation.
- **GPU verification share**: fraction of blocks that were fully recomputed
  bit-exact by peer GPUs before acceptance. Two generations, one bit: v0.2
  rows carry the export's `gpu_verified` field, v0.3 rows carry the VLDG
  record flags bit0. The column is a pure passthrough — scan adds no
  interpretation beyond the bit's value.
- **Miner leaderboard**: objective, ledger-derived metrics only — block
  counts, the first and last height a miner produced, the number of its
  blocks inside the chain's last 100 heights (an **activity window**, not an
  uptime rate: the ledger carries no presence signal), and its GPU-verified
  block count. No subjective score is computed anywhere. Recompute latency
  is not derivable from the ledger and is left untested — scan does not
  invent it.
- **Difficulty**: bits history with the retarget-v2 activation height
  (`tnet_core::RETARGET2_HEIGHT`) marked per row.

## Exit codes

| code | trigger |
|---|---|
| 0 | success (implicit — the snapshot is written and summarized on stdout) |
| 1 | every failure — usage/argument errors (no ledger path, a missing flag value), an unreadable ledger, an unknown container format (neither VLDG nor UTF-8 line-JSON), an undecodable VLDG record, zero blocks parsed, a broken emission-conservation identity (fail-closed), an output write failure, a pool-stats file that cannot be read or is not a pool snapshot |

Scan does not use a separate usage code — every failure path exits 1 with
its message on stderr.

## Layout

| path | contents |
|---|---|
| `crates/vidi-scan/` | the `vidi-scan` CLI + the page template (`page.html`) |

Cross-workspace note: depends on `tnet-core` from the sibling `vidi-node`
workspace via a relative path (valid within this monorepo) — the audit uses
the protocol's own constants. A standalone release resolves the same crate
from the published `vidi-node` repository instead — the release flow swaps
the path dependency for the published version.

## Chain export

`blocks.jsonl` is one JSON block per line, exactly the format the node
appends to its log. A future node RPC will stream the same rows; the
input contract is already fixed by the chain format itself.

## License

Apache-2.0 — see [`LICENSE`](LICENSE).

**If you use this code**, Apache-2.0 lets you use, modify and redistribute it
— including in closed-source and commercial products — without publishing your
own changes. In return, keep the attribution visible: ship the
[`LICENSE`](LICENSE) alongside the code, keep the copyright/SPDX notices in the
source files, and mark files you changed. You do
not have to credit VIDI in your product UI or marketing; the obligation
attaches to the distributed code. You may not use the VIDI name or logo as if
your product were official.
