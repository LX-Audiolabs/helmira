# Helmira

Helmira is a planned Rust/CLAP homage to [Helm by Matt Tytel](https://github.com/mtytel/helm), built with [AURA](https://github.com/LX-Audiolabs/aura) and LX Audiolabs' Slint components. The goal is to preserve Helm's recognizable section layout while using the LX color and component system.

**Current state: up to 32 dual-oscillator voices.** The CLAP instrument renders up to 32 independent voices, each mixing two AURA oscillators with Helm quadratic volume, transpose, tune, and analog waveform indices 0–4 (Sine, Triangle, Square, Pulse, Saw). Digital indices 5–10 use Saw as a stand-in. It includes Helm amp-envelope defaults, sample-accurate note on/off edges, voice stealing, MIDI fallback, and CLAP note expressions (Volume, Pan, Tuning, Pressure). It is not Helm-identical; digital Helm wavetables, filter, modulation, and preset import are not implemented. The editor is still a section placeholder.

The `crates/lx-ui-slint/` copy is sourced from `L:\LX-Audiolabs\lx-audiolabs-dev\crates\lx-ui-slint`; update it deliberately when the shared library changes. AURA is a path dependency on a sibling `../AURA` checkout (not crates.io), so framework changes are picked up without a publish. `docs/planning/` contains local, Git-ignored migration research and checklists.

License: GPL-3.0-or-later. Helm's copyright remains Matt Tytel's; future ports must retain attribution and source notices. See [LICENSE](LICENSE).

## Build

Rust 1.92+ and a working Windows native toolchain are required. Clone [AURA](http://192.168.129.29:3000/LXAudiolabs/aura) next to this repo as `../AURA`. `cargo build --workspace` checks the code; `cargo test --workspace` runs tests. The CLAP binary is produced by AURA's export layer; packaging/host validation is still pending.
