# Helmira

Helmira is a planned Rust/CLAP homage to [Helm by Matt Tytel](https://github.com/mtytel/helm), built with [AURA](https://github.com/LX-Audiolabs/aura) and LX Audiolabs' Slint components. The goal is to preserve Helm's recognizable section layout while using the LX color and component system.

**Current state: skeleton only.** The CLAP instrument exports a silent stereo output and opens a placeholder editor; it does not yet play notes, load Helm presets, or implement Helm's DSP or modulation. Do not use it as a synthesizer yet.

The `crates/lx-ui-slint/` copy is sourced from `L:\LX-Audiolabs\lx-audiolabs-dev\crates\lx-ui-slint`; update it deliberately when the shared library changes. `docs/planning/` contains local, Git-ignored migration research and checklists.

License: GPL-3.0-or-later. Helm's copyright remains Matt Tytel's; future ports must retain attribution and source notices. See [LICENSE](LICENSE).

## Build

Rust 1.92+ and a working Windows native toolchain are required. `cargo build --workspace` checks the code; `cargo test --workspace` runs tests. The CLAP binary is produced by AURA's export layer; packaging/host validation is still pending.
