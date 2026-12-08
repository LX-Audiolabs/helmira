# Helmira

[![Source checks](https://github.com/LX-Audiolabs/Helmira/actions/workflows/check.yml/badge.svg?branch=main)](https://github.com/LX-Audiolabs/Helmira/actions/workflows/check.yml)
[![Rust 1.95+](https://img.shields.io/badge/Rust-1.95%2B-dea584?logo=rust&logoColor=white)](#build)
[![Format: CLAP](https://img.shields.io/badge/Format-CLAP-4c9f70)](https://github.com/free-audio/clap)
[![License: GPL-3.0-or-later](https://img.shields.io/badge/License-GPL--3.0--or--later-blue)](LICENSE)
[![Status: In development](https://img.shields.io/badge/Status-In%20development-e3b341)](STATUS.md)

[Changelog](CHANGELOG.md) · [Development status](STATUS.md)

**In development.** This repository shares the source code; it is not a release announcement. Further fixes, sound checks, and preset work are pending.

Helmira is an independent **homage** to [Helm](https://github.com/mtytel/helm) by [Matt Tytel](https://github.com/mtytel) ([tytel.org/helm](http://tytel.org/helm)). It is a new Rust/CLAP instrument built with [AURA](https://github.com/LX-Audiolabs/aura) and LX Audiolabs' Slint components. It is **not** Helm, not a fork, and not a wrap of Helm's C++/JUCE plugin binary. The goal is Helm's voice model and recognizable section layout, with LX colors and widgets.

**Current state: up to 32 voices with two main oscillators, sub oscillator, selectable white/pink/brown noise, and a selectable per-voice stereo SVF, Moog ladder, or Steiner-Parker filter.** All voice filter paths run at host sample rate. Drive/Tanh and the cascade interstage use Helmira first-order ADAA; the Moog ladder uses AURA stage-3 ADAA. The former 2× FIR oversampler has been removed. Voice performance strip adds adjustable polyphony, MIDI pitch bend range, Helm-style portamento, legato, and sustain pedal support. Main oscillators use Helm quadratic volume, transpose, tune, Helm waveform indices 0–10 through AURA, plus Supersaw (11) and Pulse (12). Each main oscillator has independent unison with 1–15 voices (default 1), detune 0–100 cents (default 10), optional harmonize, and stereo spread. Osc1↔Osc2 cross-modulation ranges from 0 to 0.5 (default 0). Oscillator feedback ranges from −1 to 1 (default 0) and sets delay period from note pitch plus CLAP Tuning, feedback transpose, and tune. Per-voice Mod and Fil ADSRs use Helm defaults and advance alongside the amp envelope. Filter on/cutoff/resonance/keytrack/blend, `fil_env_depth`, and modulation route destination 2 are live. Sub runs two octaves below the key; `sub_octave` adds a third. Sub and noise volume use quadratic scaling and default to 0. `sub_shuffle` (ID 185) maps 0…1 → pulse-width on Square/Pulse (Square switches to Pulse when shuffle > 0); sine/tri/saw ignore it until a phase-distortion sub path exists.

**LFOs and modulation:** Each voice has a poly LFO (IDs 37–41) with 1/128–64 Hz freerun, bipolar amplitude, and phase reset on note-on. Two global mono LFOs (IDs 42–53) support free Hz or transport tempo sync. Poly sync/tempo (IDs 40–41) now work too. Sync uses Helm’s division table, including dotted and triplet rates. Missing host tempo falls back to 120 BPM; mono retrigger can free-run, reset on note-on, or follow playhead phase. Wave indices 0–10 map to AURA's Helm shapes; 11–12 are sample-and-hold and sample-and-glide. A mono 32-step sequencer (IDs 104–141) outputs bipolar values at 0.01–64 steps/sec or tempo sync, with optional half-life smoothing and free/reset/playhead retrigger. Fourteen sources (IDs 0–13, including aftertouch, note, mod wheel, and raw pitch wheel) feed 16 host-automatable route slots (IDs 54–101). Destinations span IDs 0–85, covering voice, envelope, oscillator, formant, stutter, LFO, step, and FX controls; IDs 0–12 retain their original meanings. The editor arms a source from its badge and writes bipolar amounts by dragging mapped destinations without changing base values. Pitch routes span ±12 semitones; per-oscillator transpose routes span ±48 semitones; filter cutoff routes span ±64 MIDI notes. Smooth random uses IDs 102–103 (amplitude 1, smoothing 0.9).

**FX chain (IDs 147–174 + 196–200):** Per-voice filter drive, 12/24 dB or SH shelf (resonance → −24…+24 dB gain; drive = pre-filter only) → stutter → A/E/O/I formant morph; bus distortion (type 3 = SinFold) → delay (equal-power mix, smoothed FB/time, spread/damp/ping-pong) → AURA DC blocker (product exact-zero snap) → dense stereo reverb (product-local combs/AP, L/R pre-delay, size, Time 0…1) → **Width (mid/side, 0…150%) → Mono Floor (side HP, 0…300 Hz) → Master**. Stutter and Formant process L/R independently after the stereo filter, preserving Unison Spread through both effects. Stutter freerun uses `2^control`.

Reverb feeds both tanks with fixed 75/25 stereo input crossfeed after pre-delay. Its dedicated Width control scales only the wet side signal after the allpasses, before dry/wet mixing, with 10 ms smoothing. Width 0 makes the wet signal mono; 100 preserves the coupled tank image; 150 widens it. Centered input retains the existing tank response. Hard-panned and wide stereo patches now excite both tanks, changing their hall image.

**Additional controls (IDs 175-223):** Independent oscillator unison spread, note velocity as modulation source 9 with bipolar `velocity_track`, and a product-local mono arpeggiator with free/tempo sync and five Helm-style patterns. `sub_shuffle` uses ID 185; ID 186 = Filter Soft Clip (drive tanh into SVF/shelf/MG/SAL — not a SEM topology swap), default off. Supersaw mix uses IDs 187–188; Mono Floor uses ID 189; Noise Color uses ID 190 (White/Pink/Brown); Step Play Mode uses ID 191 (forward/backward/pendulum); IDs 192–200 add arp latch, smooth random clock, delay and reverb controls. IDs 201–205 add Polyphony, Pitch Bend Range, Portamento, Portamento Type, and Legato. Width uses ID 206 (0–150%, default 100%; 0=mono). Bus order after FX: Width → Mono Floor (0–300 Hz) → Master. Filter Engine uses ID 207 (0=SVF, 1=MG, 2=SAL), preserving the existing controls and saving the choice in state. Envelope Attack/Decay/Release shapes use IDs 208–216 (−1…+1, default 0 = linear) for Amp, Filter, and Mod. Independent right delay frequency/tempo use IDs 217-218 with shared Sync; Spread offsets each channel around its own base time. Older host state initializes missing right times from the left. Native v3 presets use the declared defaults for omitted right values. Reverb Width uses ID 219 (0-150%, default 100%). Delay Left/Right Steps use IDs 220-221 (1-16, default 1). Unison Phase uses ID 222 (0-100%, default 0); ID 223 enables bounded random start phases (default off). Both affect normal unison at the next note start; legato and Supersaw retain their existing phase behavior. Next free parameter ID: **224**.

**Delay rhythm grid:** In Tempo mode, L/R counts (1-16) multiply a shared musical unit: at 1/16, L=3 and R=4 produce 3/16 and 1/4. The unit control edits both bases together; existing patches with distinct bases retain their timing and show each base next to its count until the grid is edited. Free mode keeps independent Hz and ignores counts. The delay menu offers Free (Hz) and Tempo; older host states with Dotted/Triplet modes remain audible as saved, while editing the grid selects straight Tempo.

**Free rate units:** LFO, smooth random, step, arp, delay and stutter free modes use Hz in their menus, mode buttons, values and tooltips. Higher Hz means faster operation; the UI does not imply a duration in seconds. DSP, parameter values and state formats are unchanged.

**Editor and CLAP:** VCO, mixer, VCF, Amp ADSR, and Filter ADSR knobs are wired to CLAP parameters, alongside FX, arp, step transport, 32 step values, velocity tracking, mod env, poly/mono LFOs, smooth random, and all 16 matrix routes. Per-note ParamMod supports master/amp (ID 1), osc volumes (6, 10), pitch (7, 11), fil env depth (36), poly LFO amp/frequency (37, 38), cutoff (143), resonance (144), filter blend (146), and filter drive (147). Five curated remote-control pages (Osc, Filter, Env, Mod, FX) advertise eight slots each; `clap.voice-info` reports 32 overlapping voices. Host param mapping/automation indication syncs every `helmira_controls` stem; amber rims paint on LxKnob, DragValue, Filter bars, and ADSR stage bars (toggles/cycles/matrix/step grids stay mappable without rim chrome). LFO waveform views draw a phase needle; the step sequencer highlights the current step. CLAP Tuning applies host `relative_offset` and `should_play`; scientific MIDI note names cover keys 0–127, and MIDI2 per-note pitch bend maps to ±48 semitones. Tail length reports zero with delay/reverb off and an unknown long tail when either is on. CLAP factory discovery exposes only Init; five example sounds are available as a separate Starter Pack. AURA state encode/decode is covered.

**UI layout:** LX shell header/footer with logo UI zoom 75/100/125; always-on OSC and Filter+LFO columns; FX module tabs; Arp+Step rhythm pack; MOD tabs (ENV with ADSR mini-curves, Matrix, live KB Mod source badges); toggles/cycle buttons for on/off and small enums. The performance row contains velocity tracking, Width and Mono Floor; the header contains a preset browser, Master and an output oscilloscope with stereo peak meters. Mono Floor (ID 189) high-passes the side signal at 0–300 Hz; 0 Hz bypasses it. Mixer has horizontal source level bars, with White/Pink/Brown noise selection.

Also supported: sample-accurate note on/off, voice stealing, MIDI fallback, and CLAP note expressions (Volume, Pan, Tuning, Pressure, Vibrato ~5.5 Hz pitch LFO, Brightness, Expression). Native `.helmira` presets can be opened from a file, saved into the user preset folder, and browsed; the separate Starter Pack uses that format. The category browser filters by sound category and preset name, scans user preset subfolders, and supports custom categories when saving. See [preset pack installation](presets/README.md). Helm `.helm` import is out of scope.

Envelope controls store seconds (0–16 s, matching Helm's raw 0–4 squared), with Helm quadratic taper and modulation applied in the square-root domain. LFO/step controls store Hz, with logarithmic taper and octave-domain modulation; the step minimum remains 0.01 Hz for existing patches. Arp, delay, stutter, resample and portamento retain their existing exponent parameters; editor readouts show Hz or milliseconds, and cutoff shows Hz.

Preset files use **`.helmira` v3 only**, for both factory and user patches. Versions 1 and 2 are obsolete and rejected; backward compatibility and conversion of older presets are out of scope. The format stores name, author (Designer), category, and parameter values that differ from declared defaults. License, change notes, and the legacy modulation flag are omitted. The preset browser lets users edit Designer and category when saving. All v3 presets use the current modulation behavior; exporting an older host session to v3 does not preserve legacy modulation semantics.

Host state uses a separate versioned Helmira envelope around AURA state. Older AURA v1/v2 host state retains its plain seconds/Hz values and legacy modulation behavior when loaded or resaved as host state. Existing plain CLAP automation values retain their meaning. Hosts that store normalized automation independently must remap it for the changed ranges/tapers; state migration cannot rewrite those host-owned lanes. Older Helmira builds cannot open the new state/preset format.

The `crates/lx-ui-slint/` directory is a deliberate copy of the LX Audiolabs shared UI library; update it explicitly when adopting shared UI changes. AURA 0.16 comes from crates.io (`lx-aura`, `lx-aura-editor`, `lx-aura-build`); `Cargo.lock` pins the published crates. `docs/planning/` is local, Git-ignored migration research.

## License

Helmira code is licensed under **GPL-3.0-or-later**. See [LICENSE](LICENSE). Bundled Noto Sans and Selawik fonts retain their **SIL Open Font License 1.1** terms; see [font credits and license texts](crates/lx-ui-slint/ui/FONTS.md).

[Helm](https://github.com/mtytel/helm) is copyright **Matt Tytel** and licensed under the **GNU General Public License v3.0** (`COPYING` in that repo; GitHub SPDX `GPL-3.0`). Helmira does not copy Helm's C++ sources or binary. If later slices take Helm algorithms or assets, they stay GPL-compatible and keep attribution.



## Build

Rust 1.95+, Slint `=1.19.1`, and the Windows MSVC native toolchain (Visual Studio Build Tools with Desktop development with C++) are required. `rust-toolchain.toml` selects stable Rust with rustfmt and Clippy.

AURA 0.16 comes from crates.io. `Cargo.lock` pins `lx-aura`, `lx-aura-editor`, and `lx-aura-build`. Clone Helmira alone:

```powershell
git clone https://github.com/LX-Audiolabs/Helmira.git Helmira
Set-Location Helmira
$env:RUST_MIN_STACK = '8388608'
cargo fmt --all -- --check
cargo build --workspace --locked
cargo test --workspace --locked
cargo clippy --workspace --all-targets --locked -- -D warnings
```

When adopting an AURA update, refresh the consumer lockfile and compare audio renders before accepting sound changes. The Windows GitHub workflow uses the same commands; it does not publish releases or binaries.

The larger test-thread stack is needed for DSP-state render comparisons. The workspace test command includes doctests; there are currently no executable Rust documentation examples. Linux cross-build tooling exists below, but native Linux/macOS runtime support is not covered by this Windows workflow. The native preset Open dialog is currently Windows-only.

### CLAP install (Windows)

`aura.toml` holds vendor + install path (same vendor block as the LX catalog). Optional local packaging needs `cargo-aura` on PATH, installed from an [AURA](https://github.com/LX-Audiolabs/aura) checkout (`cargo install --path tools/cargo-aura`). `cargo-aura` is not on crates.io.

```bash
cargo aura install --clap --release
# → Helmira.clap (wgpu), clap_id com.lx-audiolabs.helmira
cargo aura install --clap --release --backend gl
# → Helmira-gl.clap (OpenGL), distinct clap_id (...-gl)
# override: CLAPINS=C:\Program Files\Common Files\CLAP
```

Both can sit in the same host folder. Rescan CLAP in the DAW.

### Local zip (Windows PowerShell)

Needs `cargo-aura` on PATH. Linux zip from Windows also needs Zig + `cargo-zigbuild` (see `build-local-zip.ps1` header).

```powershell
.\build-local-zip.ps1 -Platform win
.\build-local-zip.ps1                 # win + linux
.\build-local-zip.ps1 -Vst3           # also separate win/linux VST3 zips (wgpu + gl)
# → dist/Helmira-v0.1.9-win.zip  (Helmira.clap + Helmira-gl.clap)
# → dist/Helmira-v0.1.9-win-vst3.zip  (with -Vst3; Linux: -linux-vst3.zip)
# → dist/Helmira-Starter-Presets-v0.1.9.zip (separate sound pack)
```

Optional host validation (`-j 1` always):

```powershell
.\validate-clap.ps1
```

```bash
clap-validator validate -j 1 path/to/Helmira.clap
```

Helmira now advertises only Init. For historical builds with multiple factory presets, stock clap-validator 0.4.1 requires the preset-discovery mutex fix in `scripts/clap-validator-preset-discovery-mutex.patch`.
