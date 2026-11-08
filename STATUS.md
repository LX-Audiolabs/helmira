# Helmira — durable project status

Tracked on purpose. Local `docs/` and `AGENTS.md` are **gitignored** and do
**not** survive disk loss unless you copy them. Prefer this file + git history
+ open PRs after a crash.

Last update: **2026-11-09** (3f merged; Milestone 3 complete; M4 next)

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
| 3e | SmoothRandom + Tier-A dests; IDs 102–103; src 6–7 dst 3–12 | #13 |
| **3f** | **mono step-seq mod source; IDs 104–141; `SRC_STEP_SEQ=8`** | **#14** → `main` @ `996c863` |

**Milestone 2 complete. Milestone 3 complete.**

**CLAP IDs on `main`:** **1–141**. Next free = **142**.
ID 1 = master. `sub_shuffle` no ID. `fil_env_depth` store-only until M4 filter DSP.

### Src / dst after 3f

**Sources (9):** 0 amp env, 1 mod env, 2 fil env, 3 poly LFO, 4/5 mono LFO 1/2,
6 random, 7 smooth random, **8 step seq**. Route `src` max **8**.

**Dests (13):** 0 pitch (×12), 1 amp, **2 fil cutoff (store until M4)**, 3–6
osc1/2/sub/noise vol, 7 cross (×0.5), 8 feedback, 9–10 osc transpose (×48),
11–12 osc tune. Route `dst` max **12**.

## Next

| Slice | What | Notes |
| ---: | --- | --- |
| **4a** | SVF live: on / cutoff / res / keytrack / `fil_env_depth` / blend + dest **2** | start here; AURA ready |
| **4b** | `filter_drive` + style 12/24 dB + shelf | 2× SVF cascade product-side first |
| **4c** | formant on/x/y | AURA formant helpers OK; Helm morph tables product |
| **4d** | distortion bus | map `effects::Distortion`; types after A/B |
| **4e** | delay (tempo/sync) | `DelayLine` + existing tempo helpers |
| **4f** | reverb + DC + master path | existing reverb; DC local 1-pole OK |
| later | unison stereo spread (default off); pan/velocity sources; note-out arp | |

M4 full = filter + FX chain (roadmap §4). Stutter stays product-local if/when.

## AURA for M4

**4a needs no AURA PR.** Use `StateVariableFilter`, `blend_svf_outputs`, `Adsr`.
Evidence backlog: `../AURA/docs/helmira-driven-gaps.md` **§ M4**. Promote only after
failing product A/B — no mopo SVF dump, no Helm IDs in framework.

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

## Slice 3f (merged)

- Mono Helm-style step seq: 32 steps, rate = **steps/sec** (not full-pattern Hz).
- Freerun Hz or tempo-sync via same Helm division table as LFO; BPM 120 fallback.
- Retrigger free / note-on / playhead; half-life smooth; `step_offset` **f64**.
- `SRC_STEP_SEQ=8`; IDs **104–141**; product-local phasor.
- No AURA StepGenerator; no note-out/arp in this slice.
