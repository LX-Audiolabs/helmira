# Helmira — durable project status

Tracked on purpose. Local `docs/` and `AGENTS.md` are **gitignored** and do
**not** survive disk loss unless you copy them. Prefer this file + git history
+ open PRs after a crash.

Last update: **2026-11-08** (slice 3c merged; 3d user routes in progress)

## Mission (short)

Helm homage on **CLAP + AURA** (`com.lx-audiolabs.helmira`). Sound/playability ≥
Helm where measured; **no** bit-identity. Full CLAP once real. Improve AURA from
evidence (`../AURA` path-dep). Helm presets at CLAP RC. GPL-3.0-or-later.

## Repos

| Repo | Remote | Notes |
| --- | --- | --- |
| Helmira | `http://192.168.129.29:3000/LXAudiolabs/Helmira.git` | this product |
| AURA | sibling `../AURA`, Forgejo `LXAudiolabs/aura` | path-dep, workspace **0.14.3** + **Unreleased** (`ModRoute.scale`, tempo, …) |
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
| 3a | mod + fil envelopes; empty `ModRouteTable<64>`; IDs 28–36 | #9 |
| 3b | poly LFO freerun Hz + note-on reset; IDs 37–41; `SRC_POLY_LFO` | #10 |
| **3c** | **mono LFO 1/2 + tempo-sync (poly 40–41 too); IDs 42–53** | **#11** → `main` @ `a56b18a` |

Milestone 2 oscillator chain complete. Milestone 3 in progress.

**CLAP IDs on `main`:** **1–53**. Next free = **54** (3d takes 54–101 → next 102).
ID 1 = master. `sub_shuffle` no ID. `fil_env_depth` store-only until M4.

## Next

| Slice | What | Notes |
| ---: | --- | --- |
| **3d** | User routes / amounts | **in progress** branch `feature/user-mod-routes`; 16 CLAP slots IDs 54–101; rebuild table each render; pitch `new_scaled` scale 12 |
| 3e | SmoothRandom + more dests | |
| 3f | Step-Seq (local) | |
| M4 | Filter + `fil_env_depth` + SVF blend | |
| later | Unison stereo spread (new IDs, default off) | |

## AURA ready (Unreleased on path-dep)

Tempo helpers, LFO phase, `ModRouteTable`, `ModRoute::scale` / `new_scaled`,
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
- No extra worktree (work on feature branch in-place).

## Slice 3c (merged)

- Two global mono LFOs; sources 4/5. Poly sync/tempo 40–41 live.
- Helm division table + dotted/triplet; BPM 120 fallback.
- Mono retrigger free / note-on / playhead; freerun playhead = wall-time × free Hz.
- Nyquist bound extreme tempo rates.

## Slice 3d (this branch)

- 16 user route slots as CLAP params (src/dst/amount); amount 0 = off → dry.
- Rebuild `ModRouteTable` once per `render_range` from slots.
- Pitch scale 12 st via `ModRoute::new_scaled`; amp/fil scale 1.
- No UI, no new sources/dests beyond existing src 0–5 / dst 0–2.
