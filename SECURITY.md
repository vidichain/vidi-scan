# Security policy

## Reporting a vulnerability

Report suspected vulnerabilities to **dev@vidichain.com** (or open a GitHub
security advisory on this repository). Include the affected crate, a
minimal reproduction, and the commit you tested against. Please do not
open a public issue for an unpatched vulnerability.

## Scope

- Snapshot accuracy: the height, difficulty, supply-conservation and miner-roster
  faces must reflect the chain they were read from; a snapshot that invents,
  drops or reorders blocks is a defect. Conservation is arithmetic, not
  narrative - the numbers must reconcile exactly.
- Zero-JS as a property: the served pages carry no executable code; a build
  that injects scripts is a vulnerability by definition.
- Hostile chain data: truncated, non-JSON or oversized node answers are
  refused as typed errors, never a crash.

## What this crate will never do

The tool reads and reports on chain data the caller points it at. It never
phones home; a build that does is a vulnerability by definition.
