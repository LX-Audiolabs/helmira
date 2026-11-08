# Helmira

Helmira is an independent **homage** to [Helm](https://github.com/mtytel/helm) by [Matt Tytel](https://github.com/mtytel) ([tytel.org/helm](http://tytel.org/helm)). It is a new Rust/CLAP instrument built with [AURA](https://github.com/LX-Audiolabs/aura) and LX Audiolabs' Slint components. It is **not** Helm, not a fork, and not a wrap of Helm's C++/JUCE plugin binary. The goal is Helm's voice model and recognizable section layout, with LX colors and widgets.

**Current state: up to 32 voices with two main oscillators, sub oscillator, and white noise.** Main oscillators use Helm quadratic volume, transpose, tune, and analog waveform indices 0–4 (Sine, Triangle, Square, Pulse, Saw); digital indices 5–10 use Saw as a stand-in. Each main oscillator has independent unison with 1–15 voices (default 1), detune 0–100 cents (default 10), and optional harmonize. Osc1↔Osc2 cross-modulation has a raw amount range of 0–0.5 and defaults to 0. Oscillator feedback ranges from −1 to 1, defaults to 0, and sets delay period from note pitch plus CLAP Tuning, feedback transpose, and tune. Per-voice Mod and Fil ADSRs use Helm defaults and advance alongside the amp envelope, but currently leave the dry mix unchanged; the modulation route table is empty. `fil_env_depth` is stored only until filter DSP lands. Sub runs two octaves below the key, with `sub_octave` adding a third; its volume is quadratic and defaults to 0. White noise also has quadratic volume, default 0. `sub_shuffle` is not implemented. Also: sample-accurate note on/off, voice stealing, MIDI fallback, CLAP note expressions (Volume, Pan, Tuning, Pressure). Not Helm-identical: no Helm wavetables, filter DSP, active mod matrix, or preset import yet. The editor is still a section placeholder.

The `crates/lx-ui-slint/` copy is sourced from `L:\LX-Audiolabs\lx-audiolabs-dev\crates\lx-ui-slint`; update it deliberately when the shared library changes. AURA is a path dependency on a sibling `../AURA` checkout (not crates.io). `docs/planning/` is local, Git-ignored migration research.

Each voice also has a poly LFO that resets phase on note-on and runs freely at 0.01–20 Hz (ID 38; default 1 Hz). ID 37 scales its bipolar output. It is a `ModRouteTable` source, with no default route, so it does not alter the default sound. Wave indices 5–10 fall back to sine; 11 and 12 use sample-and-hold. IDs 40–41 store sync and tempo selections for slice 3c. Helm presets use a −7…6 “secs” frequency control; conversion to Hz (working assumption `2^control`) is deferred to preset import and needs verification against a Helm factory preset.

## License

Helmira is licensed under **GPL-3.0-or-later**. See [LICENSE](LICENSE).

[Helm](https://github.com/mtytel/helm) is copyright **Matt Tytel** and licensed under the **GNU General Public License v3.0** (`COPYING` in that repo; GitHub SPDX `GPL-3.0`). Helmira does not copy Helm's C++ sources or binary. If later slices take Helm algorithms or assets, they stay GPL-compatible and keep attribution.

Unmodified Helm factory patches used as **test fixtures** are **CC BY 4.0**, not GPL. They are not shipped in the plugin. Authors and paths: [tests/fixtures/helm/NOTICE.md](tests/fixtures/helm/NOTICE.md).

## Build

Rust 1.92+ and a working Windows native toolchain are required. Clone AURA next to this repo as `../AURA`. `cargo build --workspace` checks the code; `cargo test --workspace` runs tests. The CLAP binary is produced by AURA's export layer; packaging/host validation is still pending.
