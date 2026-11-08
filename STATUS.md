# Helmira — durable project status

Tracked on purpose. Local `docs/` and `AGENTS.md` are **gitignored** and do
**not** survive disk loss unless you copy them. Prefer this file + git history
+ open PRs after a crash.

Last update: **2026-11-08** (slice 3c mono LFOs and tempo sync implemented)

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

| Slice | What | PR |
| ---: | --- | ---: |
| 1a | 32 voices + note expressions | #3 |
| 1b | dual osc | #4 |
| 1c | sub + white noise | #5 |
| 1d | cross-mod | #6 |
| 1e | oscillator feedback | #7 |
| 1f | unison 1–15, detune, harmonize; IDs 22–27 | #8 |
| **3a** | **mod + fil envelopes; empty `ModRouteTable<64>`; IDs 28–36** | **#9** |
| **3b** | **poly LFO freerun Hz + note-on reset; IDs 37–41; `SRC_POLY_LFO`** | **#10** → `main` @ `50650fc` |

Milestone 2 oscillator chain complete. Milestone 3 in progress.

**CLAP IDs on `main`:** **1–41**. Next free = **42** (3c takes 42–53 → next 54).
ID 1 = master. `sub_shuffle` no ID. `fil_env_depth` store-only until M4.
Feature branch `feature/mono-lfo-tempo` wires poly sync/tempo IDs 40–41 and adds mono LFO IDs 42–53.

## Next

| Slice | What | Notes |
| ---: | --- | --- |
| **3c** | Mono-LFO 1/2 + transport tempo-sync | **implemented** on branch `feature/mono-lfo-tempo`; IDs 42–53; poly sync/tempo 40–41 active; next free ID 54 |
| 3d | User routes / amounts | fill `ModRouteTable` |
| 3e | SmoothRandom + more dests | |
| 3f | Step-Seq (local) | |
| M4 | Filter + `fil_env_depth` + SVF blend | |
| later | Unison stereo spread (new IDs, default off) | |

## AURA ready (Unreleased on path-dep)

`../AURA/docs/helmira-driven-gaps.md`: tempo helpers, LFO phase, `ModRouteTable`,
`blend_svf_outputs`, `unison_voice_pan_gains`, `SmoothRandom`.

## Local-only risk

`docs/planning/*`, `AGENTS.md` — reconstruct from this file + git + AURA gaps.

## Validate

```bash
cargo test --workspace
cargo clippy --workspace --all-targets -- -D warnings
```

## Process

- Implementer: Codex. Reviewer: session agent → push → `tea pr create`.
- Commits English imperative. German chat. No commit `docs/` / `AGENTS.md`.
- No CHANGELOG until tagged release.

## Slice 3b

- Per-voice AURA LFO. Phase reset on every note start, including retriggers/steals.
- ID 38 is freerun Hz (0.01–20, default 1); ID 37 scales bipolar output.
- Wave indices 5–10 fall back to sine; 11 and 12 use sample-and-hold. Sync/tempo IDs 40–41 are stored only until 3c.
- LFO routes through `ModRouteTable`; empty table remains dry. Pitch routes add semitones; amp routes scale mono level.
- One pitch route depth max ±1 st (AURA `ModRoute` clamp); deeper vibrato = stacked routes or later dest scale.
- No mono LFO, filter, step-seq, SmoothRandom, user route UI, unison spread, or Helm frequency converter in 3b.

## Slice 3c

- Two global mono LFOs advance once per sample before voice rendering; source IDs 4 and 5.
- IDs 43/49 use freerun Hz when sync is 0; otherwise Helm division table with dotted 2/3 and triplet 3/2 ratios.
- Poly sync/tempo IDs 40–41 now set poly LFO tempo rate. Missing or invalid host BPM falls back to 120.
- Mono retrigger modes: free, reset on note-on, or lock phase to transport playhead. Missing beat position advances freely.
- Playhead lock: tempo-synced uses beat division; freerun uses wall-time × free Hz. Extreme tempo rates clamp at Nyquist.
- No route UI, step-seq, SmoothRandom, filter, or AURA changes in 3c. Pitch dest still ±1 st until product uses `ModRoute::new_scaled` (AURA scale already merged).
