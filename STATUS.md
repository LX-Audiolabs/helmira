# Helmira — durable project status

Tracked on purpose. Local `docs/` and `AGENTS.md` are **gitignored** and do
**not** survive disk loss unless you copy them. Prefer this file + git history
+ open PRs after a crash.

Last update: **2026-11-28** (version **0.1.6**, in development; AURA 0.15.0). Next free ID **222**

## Mission (short)

Helm homage on **CLAP + AURA** (`com.lx-audiolabs.helmira`). Sound/playability ≥
Helm where measured; **no** bit-identity. Full CLAP once real. Improve AURA from
evidence (`../AURA` path-dep). Presets are **`.helmira` only** — no Helm import.
GPL-3.0-or-later.

## Repos

| Repo | Remote | Notes |
| --- | --- | --- |
| Helmira | `http://192.168.129.29:3000/LXAudiolabs/Helmira.git` | this product |
| AURA | sibling `../AURA`, Forgejo `LXAudiolabs/aura` | path-dep, workspace crate **0.14.5** |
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
| **4b** | **Filter drive, 12/24 dB cascade, and shelf: IDs 147–149** | local merge M4 |
| **4c** | **Per-voice stutter: IDs 150–157; 48k sample capture cap** | local merge M4 |
| **4d** | **Per-voice formant morph: IDs 158–160; A/E/O/I bilinear bank** | local merge M4 |
| **4e** | **Bus distortion: IDs 161–164; type 3 maps to WaveFold** | local merge M4 |
| **4f** | **Stereo bus delay: IDs 165–170; 291k samples per channel** | local merge M4 |
| **4g** | **Always-on DC blocker + bus reverb: IDs 171–174** | local merge M4 |
| **M4.5a** | **Per-oscillator unison stereo spread: IDs 175–176** | local merge M4.5 |
| **M4.5b** | **Velocity source 9 + bipolar velocity tracking: ID 177** | local merge M4.5 |
| **M4.5c** | **Product-local mono arpeggiator: IDs 178–184** | local merge M4.5 |
| **M5a** | **VCO→VCF→ADSR controls; per-note ParamMod; tuning/tail; Init + Basic Saw** | local merge @ `907313d` |
| **M5b** | **FX/arp/step/velocity controls; IDs 1–184 unchanged** | local merge @ `a081d43` |
| **M5b.1** | **Live reverb damping/feedback; AURA DcBlocker with product exact-zero snap** | local merge |
| **M5c.1** | **Editor knobs for mod env, poly/mono LFOs, smooth random, and 16 matrix routes** | local merge |
| **UI B′** | **Layout reorganize: LX header/footer, OSC\|Filter+LFO\|FX tabs, Arp+Step pack, MOD tabs (ENV/Matrix/KB Mods), ENV ADSR mini-displays, widget fit (toggles/cycles + ui_* aliases for host sync), logo UI zoom 75/100/125. Wave/tempo stay knobs (cardinality).** | branch `feat/ui-layout-bprime` |
| **Step Play Mode** | **ID 191: Forward/Backward/Pendulum bounce; Rule 2 `index_from_step_count` + monotonic `step_count`. No Random index (Smooth Random covers motion).** | local |
| **Arp Latch + Smooth Random clock** | **ID 192 Arp Latch (held persists past note-off; 1→0 clears+releases); IDs 193–195 Smooth Random Rate/Sync/Tempo(+Freeze) — product-local clocked mono DSP replaces AURA `SmoothRandom` (target draw at hz + glide).** | local |
| **FX pimp v1** | **Dist type 3 = real SinFold (product-local; type 2 stays WaveFold); Reverb 174 renamed Time; IDs 196–198 Delay Spread/Damp/Ping-pong; IDs 199–200 Reverb Pre-Delay + Size (product-local dense BusReverb). R3 chorus deferred.** | local |
| **Voice performance strip** | **CLAP IDs 201–205: Polyphony, Pitch Bend Range, Portamento, Portamento Type, Legato; MIDI bend/CC1/aftertouch/sustain; Helm-style glide + legato envelope continuity.** | local branch |
| **Mod matrix expand + routing UX** | **Sources 0–13, destinations 0–85, sparse 16 routes; source badges arm; armed drag edits route amount live; Ctrl+click inspects and disconnects routes; RMB keeps base-default reset.** | local branch |
| **Mod amount visuals** | **Green route-depth fan + live source marker on knobs/bars/formant XY; connected badges stay green after disarm; formant BP makeup √Q×2.25 keeps A/I corners playable.** | branch `feat/mod-amount-visuals` |
| **SH + Delay/Reverb ship** | **SH resonance → −24…+24 dB shelf gain (drive = pre-filter only); ParamMod ID 144 hits SH shelf; delay √wet + FB/time/mix smoothing, spread/damp/PP kept; product-local `BusReverb` 8comb+4AP stereo, equal-power wet, Time 0…1→0.3…3s T60, L/R pre-delay. IDs 165–174, 196–200 unchanged; next free **206**.** | `main` @ `aed24fd` |
| **SH UI Task 5** | **Filter graph SH: Y-drag + curve + Res bar = shelf gain (not drive/Q); subtitle SH; reverb init size from params.** | local |
| **ADSR graph handles** | **ENV graph hover dots drag A/D/S/R; bars + host callbacks follow; RMB stage default; no new CLAP IDs.** | branch `feat/adsr-graph-handles` |
| **CLAP excellence P1–P3/P5** | **Param mapping/automation indication; Vibrato/Brightness/Expression; honest per-note targets 6/10/36; Warm Pad, Mono Bass, Pluck, Noise Hit factory presets. IDs 1–205 unchanged; next free 206.** | branch `feat/clap-excellence-p1-p3-p5` |
| **CLAP excellence P4/P6/P7** | **Scientific note names 0–127; host `relative_offset`/`should_play` + `tuning_changed` generation; thin UMP per-note pitch bend ±48 st. IDs 1–205 unchanged; next free 206.** | branch `feat/clap-excellence-p4-p6-p7` |

**Milestones 2–4 + M4.5 + M5a + M5b + M5b.1 + M5c.1 + SH/Delay/Reverb ship DSP on `main`. Voice performance + expanded mod routing on `main`. Next free ID **206**.**

**CLAP IDs:** **1–205** claimed (gaps none intentional beyond assigned). Next free = **206**. IDs **201–205** = Polyphony, Pitch Bend Range, Portamento, Portamento Type, Legato. ID 1 = master; IDs **185–200** retain prior assignments.

### Current modulation matrix

**Sources:** IDs 0–9 existing; 10 aftertouch, 11 note, 12 mod wheel, 13 raw pitch wheel. Route `src` max **13**.

**Destinations:** IDs 0–12 remain locked; IDs 13–85 add filter/envelopes, oscillator/unison/formant/stutter, LFO/step and FX controls. Route `dst` max **85**; 16 editable route slots remain IDs 54–101.

**Manual host checks pending:** armed drag changes only route amount live; re-arm starts from stored amount; RMB resets cutoff to 80 and preserves route; Ctrl+click source/destination lists connections; row and “Disconnect all” remove routes; empty inspect stays closed; disarmed drag still changes base value.

## M5a (merged)

- No new CLAP IDs; IDs **1–184** unchanged, next free **185**.
- Per-note ParamMod targets IDs **1, 7, 11, 143, 144, 147**: master/amp, pitch,
  cutoff, resonance, filter drive. `supports_tuning=true`; tail is zero with FX
  off and `u32::MAX` when cached delay or reverb is enabled.
- Editor exposes VCO, mixer, VCF, Amp ADSR, and Filter ADSR controls.
- AURA factory presets: Init and Basic Saw. Default AURA state encode/decode
  roundtrip covered by a unit test.

## M5b (merged)

- Editor exposes velocity tracking, stutter, formant, distortion, delay,
  reverb, arp, step transport, and all 32 step values. No new CLAP IDs;
  IDs **1–184** remain stable, next free **185**.
- Distortion type 3 maps to WaveFold. Step values need a modulation-matrix
  route to affect a sound; matrix UI is outside this slice.

## M5b.1 (merged)

- Reverb damping and feedback update live through AURA setters. IDs **1–184**
  stay unchanged; next free ID is **185**.
- Bus DC uses AURA `DcBlocker`; Helmira keeps exact-zero snap in `apply_dc`.

## M5c.1 (merged)

- Editor exposes mod envelope, poly/mono LFOs, smooth random, and 16 modulation routes.
- All 71 controls use two-way Slint binds, CLAP automation callbacks, and plain-value sync; IDs 1–184 stay unchanged, next free remains 185.

## Step Play Mode (local)

- ID **191** `Step Play Mode` 0..2 default 0. UI: `LxCycleBtn` →/←/↔ beside STEPS, centered with FREQUENCY column.
- DSP: free-run + playhead share monotonic `step_count`; display index via Rule 2 `index_from_step_count`.
- Pendulum = bounce (ends once). **No** Random index mode (explicit non-goal; Smooth Random is the noise modulator).
- Smooth Random rate/sync/tempo DSP + CLAP landed (IDs 193–195); next free **196**.

## SH + Delay/Reverb ship (closed DSP)

- Spec/plan (gitignored): `docs/superpowers/specs/2026-11-16-sh-delay-reverb-ship-design.md`, `docs/superpowers/plans/2026-11-16-sh-delay-reverb-ship.md`.
- SH: `shelf_gain_db_from_resonance`; Q=1; ParamMod 144 on shelf path.
- Delay: `equal_power_mix` + `DelaySmoother`; IDs 165–170, 196–198.
- Reverb: `src/fx_bus.rs` `BusReverb`; stereo pre-delay L/R; IDs 171–174, 199–200; Time range 0…1.
- Task 5 UI: SH graph Y-drag + curve + Res label = shelf gain; subtitle SH.
- Reverb `make_reverb` takes size from params on init/reset.

## Moog Ladder engine (local branch)

- ID **207** Filter Engine: 0=SVF (default), 1=MG, 2=SAL. Next free ID **217**.
- Per-voice AURA MoogLadder LPF; existing cutoff, resonance, Drive and DSC.
- MG ignores Blend/Style/Shelf; UI shows disabled LP bar and hides Style/Shelf.
- State round-trip and distinct rendered output covered.
- Branch `feat/moog-ladder-engine`; no commit or push requested.
- **Host A/B (2026-11-24):** difference clear at low–mid cutoff + high reso. Main complaint: **MG quieter than SVF** (ladder feedback volume-suck + 24 dB + stage-3 tanh; no makeup). **Do:** raise MG path level (fixed makeup and/or res-aware compensation) so A/B is fair — product path only, not silent AURA API change.

## 0.1.3 follow-up (2026-11-25)

- **Formant corrected:** y-up pad labels now O/I above A/E, matching the locked DSP corner mapping. Saved coordinates and modulation retain their sound. Six existing Formant tests pass; rendered label placement inspected.
- **B5 corrected:** route depth spans/live markers use DSP destination scales and nonlinear envelope/rate domains, including legacy seconds/Hz behavior. Master uses multiplicative gain; continuous pitch modulation stays fractional despite integer editing steps. Discrete DSP destinations remain rounded. Armed spans describe the selected route; the disarmed live marker sums routes.
- **B12 graph corrected; effect confirmed in host:** remove the artificial DSC EQ lift and include Drive in shelf graph gain. The tooltip identifies DSC saturation. Audio checks show waveform changes on both channels of SVF 12/24 dB, shelf and MG at 0/+18 dB Drive. **Latest host feedback (2026-11-25): DSC is audible, particularly in the SVF engine's SH (shelf) mode.** Its perceived strength depends on the filter mode. No extra DSP gain/threshold change introduced.
- **B13 analyzed:** triangle, saw and Supersaw cross-mod changes the stereo side after SVF 12/24 dB and MG. Existing cross-mod reaches extra oscillators; no additional DSP fix demonstrated. This confirms routing behavior, not subjective Helm sound equivalence.

## 0.1.4 follow-up (2026-11-25)

- **Stereo Formant/Stutter:** independent preallocated capture buffers and Formant banks now process L/R after the stereo filter. Stutter timing remains linked through identical controls; mono timing and Formant gain are preserved. Old stereo patches intentionally gain wet side processing. Stutter resets invalidate captures without clearing 48k samples per channel on note events. Upstream oscillator feedback remains unchanged; bus delay/reverb already preserve stereo.
- **ENV appearance:** confirmed by user as matching the desired Helm-style display; no further visual correction requested.
- **Deferred:** B10 reverb character, future oscillator Width/Pulse Mix and ADSR curve shapes. MG level, ARP arrangement and VEL TRACK centering accepted by user and included in the 0.1.3 follow-up.
- **Verification:** 380 unit + 2 integration tests pass after the stereo migration, including side processing through SVF/MG, channel isolation, mono references, shared Stutter timing and sample-rate reset. Workspace build, Clippy with warnings denied, formatting and diff checks pass. Independent stereo DSP review found no Critical/Important issues; earlier B5 review findings remain covered.

## Next

| Slice | What | IDs | Notes |
| ---: | --- | ---: | --- |
| SAL engine | Steiner-Parker beside SVF/MG | 207 (0–2) | on `main` |
| CLAP remote + playhead | Remote pages Osc/Filter/Env/Mod/FX; per-note 37/38/146; LFO needles + seq highlight | no new IDs | on `main` |
| Filter OS gate | 2× only when nonlinear | no new IDs | #27 on `main` |
| Filter ADAA | 1st-order ADAA on Drive/Tanh + cascade interstage @ host rate | no new IDs | #28 on `main` |
| Filter host-rate + hoist | Drop Moog 2× FIR (AURA ADAA); hoist coeffs; brightness cache | no new IDs | #29 on `main` |
| FX flush + reverb cache | No per-sample flush_denormal; reverb param skip-if-same | no new IDs | branch `perf/fx-flush-and-reverb-cache` |

**Closed 2026-11-24 (host):** ADSR graph; Width→Floor; preset save overlay+overwrite; Porta OFF/AUTO/ON (AUTO=overlap); Arp no hang; palette OK; Supersaw row align OK; mod uni/bi better. Soft still open: B5 dest-depth, B10 reverb mosquito, B12 soft-clip+graph, B13 cross-mod/unison A/B. ADSR curve shapes: IDs 208–216 on `feat/adsr-curve-shapes`.

**Path (live):** per-osc spread → voice filter→stutter→formant→velocity/amp; bus dist→delay→DC→reverb→**Width → Mono Floor → Master → out**. Mono arp feeds voice notes.
IDs 185–200: Sub Shuffle / Filter Soft Clip / Supersaw Mix ×2 / Mono Floor (**0…300 Hz**) / Noise Color / Step Play Mode / Arp Latch / Smooth Random clock / Delay spread-damp-style / Reverb pre-delay-size. IDs 201–205: Polyphony / Pitch Bend Range / Portamento / Portamento Type / Legato. ID **206** Width **0…150 %** (def 100; 0=mono). House: Equilibrium band widths 0…150; Meridian global 0…200 — Helmira takes 150. Next free **207**.

**FX routing lock:** fixed Helm order only. Distortion stays **post voice-sum bus** (before delay). No Dist pre/post-filter switch — filter character is SC+Drive on the voice path; Dist is separate bus FX.

**Host-only / CLAP product locks:**
- **No BPM slider** (Helm standalone had one). Tempo = CLAP host transport; missing → 120 fallback already in DSP. Sync knobs keep division index only.
- **No on-screen keyboard** (Helm bottom keys). Notes from host/MIDI only.
- Later FX pimp backlog (BitCrush, delay aux, width, chorus): park only — no C++ wrap, no Vital reorder UI.

**Plan (closed):** `docs/superpowers/plans/2026-11-16-sh-delay-reverb-ship.md` (Tasks 0–6)

## AURA after M5b.1

Primitives used: SVF, Biquad shelf, `soft_clip_tanh`, `db_to_amplitude`,
FormantFilter/Vowel, Distortion, DelayLine, tempo helpers, `DcBlocker`.
Stutter, dense bus reverb (`BusReverb`), SinFold type 3 = product-local.
Known product shortcuts:
- exact-zero DC snap remains product policy in Helmira
- SH Peak shelf ≠ Helm band-shelf math exact (ship Peak)
Promote AURA only after failing product A/B — `../AURA/docs/helmira-driven-gaps.md`.
M4.5 uses existing `unison_voice_pan_gains` and tempo helpers. No AURA change required for SH/Delay/Reverb ship.

## Later (flag, not scheduled)

- **Filter types:** Moog Ladder + Steiner-Parker (SAL) on ID **207** (0=SVF, 1=MG, 2=SAL). SEM is the existing 12 dB SVF recipe — no extra type. Later: MS-20, Polivoks — **in `aura-dsp` first** (already present), Helmira wires. Note: `docs/superpowers/specs/future-filter-types-note.md`. Keep 142–149.
- **ADSR curve shapes:** Amp/Fil/Mod A/D/R continuous −1…+1 on IDs **208–216** on `main`. Linear default. Graph follows DSP.

## Local-only risk

`docs/planning/*`, `AGENTS.md` — reconstruct from this file + git + AURA gaps.

## Validate

```bash
cargo test --workspace
cargo clippy --workspace --all-targets -- -D warnings
cargo aura install --clap --release
# Local zip: .\build-local-zip.ps1 -Platform win
# clap-validator ≥0.4.1 stock hangs on preset-discovery-crawl/load when ≥2
# factory container presets (Mutex re-lock in begin_preset→flush_preset).
# Patch: scripts/clap-validator-preset-discovery-mutex.patch (upstream-worthy).
# After patch: .\validate-clap.ps1   (or clap-validator validate -j 1 path/to/Helmira.clap)
```

## Process

- Implementer: Codex. Reviewer: session agent → push → `tea pr create`.
- Commits English imperative. German chat. No commit `docs/` / `AGENTS.md` / `.superpowers/`.
- Forgejo `pre-receive` rejects those paths; local: `git config core.hooksPath .githooks`. If they were force-added: `scripts/ensure-docs-untracked.sh`.
- Maintain `CHANGELOG.md` from 0.1.3 onward; keep untagged versions marked Unreleased. Work on feature branch in-place.

## Slice 3f (merged)

- Mono Helm-style step seq: 32 steps, rate = **steps/sec** (not full-pattern Hz).
- Freerun Hz or tempo-sync via same Helm division table as LFO; BPM 120 fallback.
- Retrigger free / note-on / playhead; half-life smooth; `step_offset` **f64**.
- `SRC_STEP_SEQ=8`; IDs **104–141**; product-local phasor.
- No AURA StepGenerator; no note-out/arp in this slice.
