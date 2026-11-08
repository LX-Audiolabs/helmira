# Helmira — durable project status

Tracked on purpose. Local `docs/` and `AGENTS.md` are **gitignored** and do
**not** survive disk loss unless you copy them. Prefer this file + git history
+ open PRs after a crash.

Last update: **2026-11-08** (slice 3f step sequencer implemented on feature branch)

## Mission (short)

Helm homage on **CLAP + AURA** (`com.lx-audiolabs.helmira`). Sound/playability ≥
Helm where measured; **no** bit-identity. Full CLAP once real. Improve AURA from
evidence (`../AURA` path-dep). Helm presets at CLAP RC. GPL-3.0-or-later.

## Repos

| Repo | Remote | Notes |
| --- | --- | --- |
| Helmira | `http://192.168.129.29:3000/LXAudiolabs/Helmira.git` | this product |
| AURA | sibling `../AURA`, Forgejo `LXAudiolabs/aura` | path-dep, workspace crate **0.14.3** + **Unreleased** |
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
| 3d | 16 user route slots IDs 54–101; pitch scale 12 | #12 |
| **3e** | **SmoothRandom + Tier-A dests; IDs 102–103; src 6–7 dst 3–12** | **#13** → `main` @ `01a88fe` |

Milestone 2 complete. Milestone 3 implemented; 3f pending review/merge.

**CLAP IDs on `main`:** **1–103**. Slice 3f branch adds **104–141**; next free after merge = **142**.
ID 1 = master. `sub_shuffle` no ID. `fil_env_depth` store-only until M4.

## Next

| Slice | What | Notes |
| ---: | --- | --- |
| **3f** | Step-Seq (local mod source) | implemented on `feature/step-seq`; pending review/merge |
| M4 | Filter + `fil_env_depth` + SVF blend | |
| later | Unison stereo spread; pan/velocity sources; note-out arp | |

## AURA for 3f

**No new AURA APIs.** Use existing tempo helpers + Transport. Step generator stays
product-local (gaps §10). Note-out sequencer/arp is a different future track.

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
- No CHANGELOG until tagged release. Work on feature branch in-place.

## Slice 3e (merged)

- `SRC_RANDOM=6`, `SRC_SMOOTH_RANDOM=7`; params 102–103.
- Dests 3–12 Tier-A; LFO 11/12 stay S&H.

## Slice 3f (this branch)

- Mono Helm-style step seq: 32 steps, rate Hz freerun or tempo-sync, smooth, retrigger.
- `SRC_STEP_SEQ=8`; route src max 8.
- IDs 104–141; next free = 142. Product-local phasor; no AURA StepGenerator, note-out, or UI.
