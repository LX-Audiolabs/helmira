# Helmira

Helmira is an independent **homage** to [Helm](https://github.com/mtytel/helm) by [Matt Tytel](https://github.com/mtytel) ([tytel.org/helm](http://tytel.org/helm)). It is a new Rust/CLAP instrument built with [AURA](https://github.com/LX-Audiolabs/aura) and LX Audiolabs' Slint components. It is **not** Helm, not a fork, and not a wrap of Helm's C++/JUCE plugin binary. The goal is Helm's voice model and recognizable section layout, with LX colors and widgets.

**Current state: up to 32 voices with two main oscillators, sub oscillator, white noise, and a per-voice SVF filter.** Main oscillators use Helm quadratic volume, transpose, tune, and analog waveform indices 0–4 (Sine, Triangle, Square, Pulse, Saw); digital indices 5–10 use Saw as a stand-in. Each main oscillator has independent unison with 1–15 voices (default 1), detune 0–100 cents (default 10), optional harmonize, and stereo spread. Osc1↔Osc2 cross-modulation ranges from 0 to 0.5 (default 0). Oscillator feedback ranges from −1 to 1 (default 0) and sets delay period from note pitch plus CLAP Tuning, feedback transpose, and tune. Per-voice Mod and Fil ADSRs use Helm defaults and advance alongside the amp envelope. Filter on/cutoff/resonance/keytrack/blend, `fil_env_depth`, and modulation route destination 2 are live. Sub runs two octaves below the key; `sub_octave` adds a third. Sub and white-noise volume use quadratic scaling and default to 0. `sub_shuffle` (ID 185) maps 0…1 → pulse-width on Square/Pulse (Square switches to Pulse when shuffle > 0); sine/tri/saw ignore it until a phase-distortion sub path exists.

**LFOs and modulation:** Each voice has a poly LFO (IDs 37–41) with 0.01–20 Hz freerun, bipolar amplitude, and phase reset on note-on. Two global mono LFOs (IDs 42–53) support free Hz or transport tempo sync. Poly sync/tempo (IDs 40–41) now work too. Sync uses Helm’s division table, including dotted and triplet rates. Missing host tempo falls back to 120 BPM; mono retrigger can free-run, reset on note-on, or follow playhead phase. Wave indices 0–4 map to AURA shapes, 5–10 fall back to sine, and 11–12 use sample-and-hold. A mono 32-step sequencer (IDs 104–141) outputs bipolar values at 0.01–20 steps/sec or tempo sync, with optional half-life smoothing and free/reset/playhead retrigger. Ten sources (amp/mod/filter envelopes, poly and mono LFOs, note-triggered random, smooth random, step sequencer, and note velocity) feed 16 host-automatable route slots (IDs 54–101); route sources span 0–9. Routes affect pitch, amp, filter cutoff, oscillator/sub/noise volume, cross-mod, feedback, and per-oscillator transpose/tune. Pitch routes span ±12 semitones; per-oscillator transpose routes span ±48 semitones; filter cutoff routes span ±64 MIDI notes. Smooth random uses IDs 102–103 (amplitude 1, smoothing 0.9). Helm preset frequency uses a −7…6 control (display “secs”); conversion to Hz (`2^control` working assumption) remains deferred to preset import.

**M4 FX chain (IDs 147–174):** Per-voice filter drive, 12/24 dB style and shelf → stutter → A/E/O/I formant morph; bus distortion → delay → AURA DC blocker → reverb. Stutter freerun uses `2^control`; reverb damping and feedback update live through AURA setters, with Helmira retaining its exact-zero DC snap.

**M4.5 DSP leftovers (IDs 175–184):** Independent oscillator unison spread, note velocity as modulation source 9 with bipolar `velocity_track`, and a product-local mono arpeggiator with free/tempo sync and five Helm-style patterns. `sub_shuffle` uses ID 185; ID 186 = Filter Soft Clip (drive tanh into SVF/shelf — not a SEM topology swap). Next free parameter ID: **187**.

**M5a editor and CLAP:** VCO, mixer, VCF, Amp ADSR, and Filter ADSR knobs are wired to CLAP parameters. Per-note ParamMod supports master/amp (ID 1), pitch (IDs 7 and 11), cutoff (143), resonance (144), and filter drive (147). Tuning is advertised, and tail length reports zero with delay/reverb off and an unknown long tail when either is on. Factory presets include Init and Basic Saw; AURA state encode/decode is covered.

M5b editor adds FX, arp, step transport, 32 step values, and velocity tracking controls.
M5c.1 editor exposes mod env, poly/mono LFOs, smooth random, and all 16 matrix routes.

**UI layout B′** (feature branch): LX shell header/footer with logo UI zoom 75/100/125; always-on OSC and Filter+LFO columns; FX module tabs; Arp+Step rhythm pack; MOD tabs (ENV with ADSR mini-curves, Matrix, KB Mods placeholder); toggles/cycle buttons for on/off and small enums; `velocity_track` in the footer.

Also supported: sample-accurate note on/off, voice stealing, MIDI fallback, and CLAP note expressions (Volume, Pan, Tuning, Pressure). Helm preset import, portamento, and Helm wavetables remain future work.

The `crates/lx-ui-slint/` copy is sourced from `L:\LX-Audiolabs\lx-audiolabs-dev\crates\lx-ui-slint`; update it deliberately when the shared library changes. AURA is a path dependency on a sibling `../AURA` checkout (not crates.io). `docs/planning/` is local, Git-ignored migration research.

## License

Helmira is licensed under **GPL-3.0-or-later**. See [LICENSE](LICENSE).

[Helm](https://github.com/mtytel/helm) is copyright **Matt Tytel** and licensed under the **GNU General Public License v3.0** (`COPYING` in that repo; GitHub SPDX `GPL-3.0`). Helmira does not copy Helm's C++ sources or binary. If later slices take Helm algorithms or assets, they stay GPL-compatible and keep attribution.

Unmodified Helm factory patches used as **test fixtures** are **CC BY 4.0**, not GPL. They are not shipped in the plugin. Authors and paths: [tests/fixtures/helm/NOTICE.md](tests/fixtures/helm/NOTICE.md).

## Build

Rust 1.92+ and a working Windows native toolchain are required. Clone AURA next to this repo as `../AURA`. `cargo build --workspace` checks the code; `cargo test --workspace` runs tests. The CLAP binary is produced by AURA's export layer; packaging/host validation is still pending.
