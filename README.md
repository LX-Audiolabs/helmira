# Helmira

Helmira is an independent **homage** to [Helm](https://github.com/mtytel/helm) by [Matt Tytel](https://github.com/mtytel) ([tytel.org/helm](http://tytel.org/helm)). It is a new Rust/CLAP instrument built with [AURA](https://github.com/LX-Audiolabs/aura) and LX Audiolabs' Slint components. It is **not** Helm, not a fork, and not a wrap of Helm's C++/JUCE plugin binary. The goal is Helm's voice model and recognizable section layout, with LX colors and widgets.

**Current state: up to 32 voices with two main oscillators, sub oscillator, and white noise.** Main oscillators use Helm quadratic volume, transpose, tune, and analog waveform indices 0–4 (Sine, Triangle, Square, Pulse, Saw); digital indices 5–10 use Saw as a stand-in. Each main oscillator has independent unison with 1–15 voices (default 1), detune 0–100 cents (default 10), and optional harmonize. Osc1↔Osc2 cross-modulation has a raw amount range of 0–0.5 and defaults to 0. Oscillator feedback ranges from −1 to 1, defaults to 0, and sets delay period from note pitch plus CLAP Tuning, feedback transpose, and tune. Per-voice Mod and Fil ADSRs use Helm defaults and advance alongside the amp envelope. Each voice also has a poly LFO (IDs 37–41): freerun 0.01–20 Hz (default 1 Hz), bipolar amp scale, phase reset on note-on, wave indices 0–4 map to AURA shapes, 5–10 fall back to sine, 11–12 use sample-and-hold; sync/tempo (40–41) are store-only until tempo-sync. LFO and envelopes are `ModRouteTable` sources; the table starts empty so the default mix stays dry. Pitch routes add semitones; amp routes scale level. `fil_env_depth` is stored only until filter DSP lands. Helm preset frequency uses a −7…6 control (display “secs”); Hz conversion (`2^control` working assumption) is deferred to preset import. Sub runs two octaves below the key, with `sub_octave` adding a third; its volume is quadratic and defaults to 0. White noise also has quadratic volume, default 0. `sub_shuffle` is not implemented. Also: sample-accurate note on/off, voice stealing, MIDI fallback, CLAP note expressions (Volume, Pan, Tuning, Pressure). Not Helm-identical: no Helm wavetables, filter DSP, user-facing mod matrix, or preset import yet. The editor is still a section placeholder.

The `crates/lx-ui-slint/` copy is sourced from `L:\LX-Audiolabs\lx-audiolabs-dev\crates\lx-ui-slint`; update it deliberately when the shared library changes. AURA is a path dependency on a sibling `../AURA` checkout (not crates.io). `docs/planning/` is local, Git-ignored migration research.

## License

Helmira is licensed under **GPL-3.0-or-later**. See [LICENSE](LICENSE).

[Helm](https://github.com/mtytel/helm) is copyright **Matt Tytel** and licensed under the **GNU General Public License v3.0** (`COPYING` in that repo; GitHub SPDX `GPL-3.0`). Helmira does not copy Helm's C++ sources or binary. If later slices take Helm algorithms or assets, they stay GPL-compatible and keep attribution.

Unmodified Helm factory patches used as **test fixtures** are **CC BY 4.0**, not GPL. They are not shipped in the plugin. Authors and paths: [tests/fixtures/helm/NOTICE.md](tests/fixtures/helm/NOTICE.md).

## Build

Rust 1.92+ and a working Windows native toolchain are required. Clone AURA next to this repo as `../AURA`. `cargo build --workspace` checks the code; `cargo test --workspace` runs tests. The CLAP binary is produced by AURA's export layer; packaging/host validation is still pending.
