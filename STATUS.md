# Helmira — durable project status

Tracked on purpose. Local `docs/` and `AGENTS.md` are **gitignored** and do
**not** survive disk loss unless you copy them. Prefer this file + git history
+ open PRs after a crash.

Last update: **2026-11-07**

## Mission (short)

Helm homage on **CLAP + AURA** (`com.lx-audiolabs.helmira`). Sound/playability ≥
Helm where measured; **no** bit-identity. Full CLAP once real. Improve AURA from
evidence (`../AURA` path-dep). Helm presets at CLAP RC. GPL-3.0-or-later.

## Repos

| Repo | Remote | Notes |
| --- | --- | --- |
| Helmira | `http://192.168.129.29:3000/LXAudiolabs/Helmira.git` | this product |
| AURA | sibling `../AURA`, Forgejo `LXAudiolabs/aura` | path-dep, now **0.14.3** |
| Helm reference | `../helm` pin `abdedd527e6e1cf86636f0f1e8a3e75b06ed166a` | analysis only; not a submodule |

## Done (merged on `main` unless noted)

Milestone **1–2 oscillator chain** (roadmap slices **1a–1f**):

| Slice | What | PR / merge |
| ---: | --- | --- |
| 1a | 32 voices + note expressions | #3 |
| 1b | dual osc | #4 |
| 1c | sub + white noise | #5 |
| 1d | cross-mod | #6 |
| 1e | oscillator feedback (Helm comb, not AURA CombFilter) | #7 → `main` @ `a895cb9` |
| **1f** | **unison 1–15, detune, harmonize; IDs 22–27** | **PR #8 open** — branch `feature/oscillator-unison` @ `5b2230c` |

Also on 1f branch: path-dep AURA **0.14.3**, `cross_sample` → `sample_offset` +
`next_sample`; invalid unison extras skip mix **and** phase advance; pure
unison formula tests.

**CLAP param IDs in use:** **1–27**. Next free after 1f merge = **28**.
ID 1 = master (not Helm `volume`). `sub_shuffle` has **no** ID yet.

## Open right now

1. **Merge PR #8** then local `git checkout main && git pull`.
2. After merge: Milestone 2 oscillator chain **complete**.
3. **Not started:** Milestone 3 (envs / LFO / matrix / tempo / random / step-seq).
4. Later product extra: unison **stereo spread** (new IDs ≥28, default off) — not Helm.

## AURA work (survives in AURA git)

Tracked doc (force-added under ignored `docs/`):

- `../AURA/docs/helmira-driven-gaps.md` — commit `744f26d` on AURA `main`
- Link from `../AURA/docs/refinement-backlog.md`
- AURA **CHANGELOG** has **[0.14.3]** (`sample_offset`); gaps doc itself is
  backlog, not a changelog “feature” line

### AURA P0 before / with Helmira M3 sync slices

- Tempo/beat helpers (`bpm → hz`, beats → phase)
- `Lfo::{reset_phase,set_phase,phase}`

### AURA P1 after Helmira prototype

- Generic RT **N-slot route table** (not expand toy 8×8 `ModMatrix` enums)
- Decision already: Helmira builds **N-slot matrix from day 1** of M3 (not
  temporary hardwires)

## Local-only (risk on PC death)

| Path | Content | Risk |
| --- | --- | --- |
| `docs/planning/*` | roadmap, per-slice plans, param contract | **lost if disk dies** |
| `AGENTS.md` | agent rules (caveman, ponytail, hard rules) | **lost if disk dies** |

Reconstruct from: this `STATUS.md`, `README.md`, git log/PRs, AURA
`helmira-driven-gaps.md`, Helm clone pin above.

Optional recovery: re-copy planning from backup or re-derive contract from
`src/lib.rs` param attrs + tests.

## What we explicitly do **not** keep yet

- No Helmira **CHANGELOG** until a **tagged** release (product decision).
- No `aura.toml` required for `cargo test` (only aura install/watch).
- No CHANGELOG spam for every internal slice — git + PRs + this status.

## Next slice hint (after #8 + pause)

Milestone **3a**: second/third envelopes (mod/filter) on existing `Adsr`, still
mostly AURA-as-is. Parallel optional: AURA P0 tempo + LFO phase in AURA repo.

## Validate commands

```bash
cargo test --workspace
cargo clippy --workspace --all-targets -- -D warnings
```

## Agent / process notes

- Implementer often **Codex**; this agent reviews/fixes, push, `tea pr create`.
- German in/out; commits English imperative.
- Never commit `docs/` or `AGENTS.md` unless policy changes.
