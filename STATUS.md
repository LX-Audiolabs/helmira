# Helmira — durable project status

Tracked on purpose. Local `docs/` and `AGENTS.md` are **gitignored** and do
**not** survive disk loss unless you copy them. Prefer this file + git history
+ open PRs after a crash.

Last update: **2026-11-08** (slice 3e SmoothRandom + Tier-A destinations implemented on feature branch)

## Mission (short)

Helm homage on **CLAP + AURA** (`com.lx-audiolabs.helmira`). Sound/playability ≥
Helm where measured; **no** bit-identity. Full CLAP once real. Improve AURA from
evidence (`../AURA` path-dep). Helm presets at CLAP RC. GPL-3.0-or-later.

## Repos

| Repo | Remote | Notes |
| --- | --- | --- |
| Helmira | `http://192.168.129.29:3000/LXAudiolabs/Helmira.git` | this product |
| AURA | sibling `../AURA`, Forgejo `LXAudiolabs/aura` | path-dep, workspace crate **0.14.3** + **Unreleased** APIs (git tag may lag; CHANGELOG `[Unreleased]` has scale/SmoothRandom/tempo) |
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
| 3b | poly LFO freerun Hz + note-on reset; IDs 37–41 | #10 |
| 3c | mono LFO 1/2 + tempo-sync; IDs 42–53 | #11 |
| **3d** | **16 user route slots IDs 54–101; rebuild table; pitch scale 12** | **#12** → `main` @ `0062dd7` |

Milestone 2 complete. Milestone 3 in progress.

**CLAP IDs on `main`:** **1–101**. Slice 3e branch adds **102–103**; next free after merge = **104**.
ID 1 = master. `sub_shuffle` no ID. `fil_env_depth` store-only until M4.

## Next

| Slice | What | Notes |
| ---: | --- | --- |
| **3e** | SmoothRandom + Tier-A dests | implemented on `feature/smooth-random-dests`; pending review/merge |
| **3f** | Step-Seq (local) | next |
| M4 | Filter + `fil_env_depth` + SVF blend | |
| later | Unison stereo spread (new IDs, default off); pan/velocity sources | |

## AURA ready (path-dep)

`0.14.3` workspace + Unreleased: tempo, LFO phase, `ModRouteTable`, `new_scaled`,
`SmoothRandom`, `blend_svf_outputs`, `unison_voice_pan_gains`.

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
- No CHANGELOG until tagged release. Work on feature branch in-place (no extra worktree).

## Slice 3d (merged)

- 16 slots CLAP 54–101; amount 0 = off; rebuild each `render_range`.
- Pitch `new_scaled` scale 12; amp/fil scale 1.

## Slice 3e (this branch)

- `SRC_RANDOM=6` note-on bipolar (Helm TriggerRandom).
- `SRC_SMOOTH_RANDOM=7` mono AURA SmoothRandom; params 102 amp, 103 smooth def 0.9.
- Route src max 7, dst max 12.
- Dests 3–12: osc1/2/sub/noise vol; cross (0.5); feedback; osc1/2 transpose (48); osc1/2 tune (1).
- Filter cutoff still store-only; no pan dest, step-seq, or LFO-12 rewrite (stays S&H).
- IDs 1–103 on branch; next free = 104.
