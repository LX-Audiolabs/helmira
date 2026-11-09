# Helmira — durable project status

Tracked on purpose. Local `docs/` and `AGENTS.md` are **gitignored** and do
**not** survive disk loss unless you copy them. Prefer this file + git history
+ open PRs after a crash.

Last update: **2026-11-09** (4a on main; 4b–4g live on `feat/m4-fx-chain`)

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

## Done (on `main` or current feature branch)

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
| **4a** | **Per-voice SVF: IDs 142–146; cutoff route dest 2 live (×64)** | local merge @ `f2ea43f` |
| **4b** | **Filter drive, 12/24 dB cascade, and shelf: IDs 147–149** | live on `feat/m4-fx-chain` |
| **4c** | **Per-voice stutter: IDs 150–157; 96k sample product buffer** | live on `feat/m4-fx-chain` |
| **4d** | **Per-voice formant morph: IDs 158–160; A/E/O/I bilinear bank** | live on `feat/m4-fx-chain` |
| **4e** | **Bus distortion: IDs 161–164; type 3 maps to WaveFold** | live on `feat/m4-fx-chain` |
| **4f** | **Stereo bus delay: IDs 165–170; 300k samples per channel** | live on `feat/m4-fx-chain` |
| **4g** | **Always-on DC blocker + bus reverb: IDs 171–174** | live on `feat/m4-fx-chain` |

**Milestone 2 complete. Milestone 3 complete. Slice 4a on `main`; 4b–4g on branch.**

**CLAP IDs on `main`:** **1–146**. On `feat/m4-fx-chain`: **1–174**, next free = **175**.
ID 1 = master. `sub_shuffle` no ID. `fil_env_depth` drives filter cutoff.

### Src / dst after 3f

**Sources (9):** 0 amp env, 1 mod env, 2 fil env, 3 poly LFO, 4/5 mono LFO 1/2,
6 random, 7 smooth random, **8 step seq**. Route `src` max **8**.

**Dests (13):** 0 pitch (×12), 1 amp, **2 fil cutoff (live in 4a, ×64)**, 3–6
osc1/2/sub/noise vol, 7 cross (×0.5), 8 feedback, 9–10 osc transpose (×48),
11–12 osc tune. Route `dst` max **12**.

## Next

| Slice | What | IDs | Notes |
| ---: | --- | ---: | --- |
| later | unison stereo spread; pan/velocity sources; note-out arp | | |

**Path:** voice filter→stutter→formant→amp; bus dist→delay→DC→reverb→out.
After M4 next free ID **175**.

**Plan (gitignored docs):** `docs/superpowers/plans/2026-11-09-m4-fx-chain.md`  
**Spec:** `docs/superpowers/specs/2026-11-09-m4-fx-chain-design.md`

## AURA for M4

**No AURA PR to start 4b–4g.** Primitives ready: SVF, Biquad shelf, `soft_clip_tanh`,
`db_to_amplitude`, FormantFilter/Vowel, Distortion, DelayLine, tempo helpers, Reverb.
Stutter product-local forever in M4. Promote only after failing product A/B —
`../AURA/docs/helmira-driven-gaps.md` § M4 12–20.
Reverb damping/feedback have no live setters; Helmira applies them at init/reset.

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
