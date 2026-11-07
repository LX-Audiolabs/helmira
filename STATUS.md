# Helmira — durable project status

Tracked on purpose. Local `docs/` and `AGENTS.md` are **gitignored** and do
**not** survive disk loss unless you copy them. Prefer this file + git history
+ open PRs after a crash.

Last update: **2026-11-07** (Plan 3a implementation complete; review pending)

## Mission (short)

Helm homage on **CLAP + AURA** (`com.lx-audiolabs.helmira`). Sound/playability ≥
Helm where measured; **no** bit-identity. Full CLAP once real. Improve AURA from
evidence (`../AURA` path-dep). Helm presets at CLAP RC. GPL-3.0-or-later.

## Repos

| Repo | Remote | Notes |
| --- | --- | --- |
| Helmira | `http://192.168.129.29:3000/LXAudiolabs/Helmira.git` | this product |
| AURA | sibling `../AURA`, Forgejo `LXAudiolabs/aura` | path-dep, workspace **0.14.3** + **Unreleased** P0–P2 APIs |
| Helm reference | `../helm` pin `abdedd527e6e1cf86636f0f1e8a3e75b06ed166a` | analysis only; not a submodule |

## Done (merged on `main`)

Milestone **2 oscillator chain** complete (**1a–1f**):

| Slice | What | PR |
| ---: | --- | ---: |
| 1a | 32 voices + note expressions | #3 |
| 1b | dual osc | #4 |
| 1c | sub + white noise | #5 |
| 1d | cross-mod | #6 |
| 1e | oscillator feedback | #7 |
| 1f | unison 1–15, detune, harmonize; IDs 22–27; AURA 0.14.3 `sample_offset` | #8 |

**CLAP IDs on `main`:** **1–27**. Next free = **28**.

## In progress

| Slice | Branch | Plan (local) | IDs |
| --- | --- | --- | --- |
| **3a** Mod + Filter envelopes + empty `ModRouteTable<64>` | `feature/mod-filter-envelopes` (implementation complete; review pending) | `docs/planning/2026-11-07-mod-filter-envelopes-plan.md` | **28–36** (next free after = **37**) |

3a scope: per-voice `mod_env`/`fil_env` (`Adsr`), Helm param defaults, `fil_env_depth` **stored only** (no filter DSP), **0** matrix routes → dry mix like 1f. No LFO/tempo/user routes.

Implementer: **Codex**. Reviewer: session agent → fix; integration stays user-controlled.

## AURA ready (Unreleased on AURA `main`, path-dep)

See `../AURA/docs/helmira-driven-gaps.md` + CHANGELOG Unreleased:

- `tempo::{hz_from_tempo, phase_from_beats}`
- `Lfo::{phase, set_phase, reset_phase}`
- `ModRouteTable` / `ModRoute`
- `blend_svf_outputs`, `unison_voice_pan_gains`, `SmoothRandom`

P0/P1 checklist ticked on AURA side. Helmira 3a uses `Adsr` + empty `ModRouteTable` only.

## Later (not 3a)

- 3b poly LFO freerun + phase reset
- 3c mono LFO + transport sync
- 3d user routes / amounts
- 3e SmoothRandom / step-seq
- M4 filter + `fil_env_depth` + SVF blend
- Unison stereo spread (new IDs, default off)

## Local-only risk

`docs/planning/*`, `AGENTS.md` — reconstruct from this file + git + AURA gaps doc.

## Validate

```bash
cargo test --workspace
cargo clippy --workspace --all-targets -- -D warnings
```

## Process

- Commits English imperative. German chat. No commit `docs/` / `AGENTS.md`.
- No CHANGELOG until tagged release.
