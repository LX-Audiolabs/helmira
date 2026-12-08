# Helmira development status

Last updated: **2026-12-08**. Version **0.1.9 — Unreleased** (0.1.7 shared with beta testers).

Helmira is in active development. The GitHub mirror shares source code;
it does not announce a release or a completed sound/preset library.
Further fixes, host checks, sound comparisons, and presets remain to be done.

## Current baseline

- CLAP instrument, ID `com.lx-audiolabs.helmira`; GPL-3.0-or-later code.
- Rust 1.95+, edition 2024, Slint `=1.19.1`, AURA 0.17.0 from crates.io.
  `Cargo.lock` pins `lx-aura`, `lx-aura-editor`, and `lx-aura-build`. Default UI
  backend is wgpu (`backend-wgpu`); optional `backend-gl` matches AURA 0.17.
- The shared `crates/lx-ui-slint/` copy is updated deliberately; font licenses
  are included beside its assets.
- Stable parameter IDs **1–223**; next free ID **224**. ID 1 is Master.
- Native presets use **`.helmira` v3 only**. Host-state compatibility is
  separate. No old preset conversion or Helm `.helm` import.
- Only Init is embedded and advertised in CLAP factory discovery. Basic Saw,
  Warm Pad, Mono Bass, Pluck and Noise Hit form a separate Starter Pack.
  See [preset installation](presets/README.md).

## Implemented

- Up to 32 voices, dual oscillators with independent unison/spread, sub,
  colored noise, feedback, three shaped ADSRs, poly/mono LFOs, smooth random,
  step sequencer, and 16 modulation routes with 14 sources.
- Shared PHASE/RND controls for normal unison start phases, sampled on note-on;
  legato and Supersaw retain their existing phase behavior.
- SVF, Moog ladder, and Steiner-Parker filters. All paths run at host rate;
  Drive/Tanh and cascade interstage use Helmira ADAA, Moog uses AURA ADAA.
  The previous 2× FIR oversampling path has been removed.
- Stereo voice filter → stutter → formant → velocity/amp; bus distortion →
  delay → DC blocker → reverb → Width → Mono Floor → Master.
- Arpeggiator with latch/sustain, sample-accurate notes, note expressions,
  per-note parameter modulation on advertised targets, tuning, NOTE_END,
  MIDI fallback, remote-control pages, state, and factory preset discovery.
- Editor parameter wiring, modulation routing, ADSR/filter graphs,
  LFO/step playheads, preset browser, output scope, and peak meters.
- Filter coefficient hoisting, brightness coefficient caching, and reverb
  parameter caching; audio callback uses AURA FTZ/DAZ protection.

See [README](README.md) for behavior and [CHANGELOG](CHANGELOG.md) for history.
Older parameter milestones and removed DSP paths in the changelog describe
their respective historical versions, not the current baseline.

## Still open

- Additional fixes and presets; this list does not freeze that work.
- Expand the separate preset library, especially with newer synthesis and FX
  features; sound-design planning is the next step.
- Host smoke check for the new category browser: filtering, category selection
  while saving, and loading external packs. Existing synthesis/FX acceptance
  below remains complete.
- Deferred and unscheduled: oscillator Width/Pulse Mix and possible MS-20/
  Polivoks filter wiring through existing AURA primitives.
- Native Linux/macOS runtime validation and native preset Open dialogs:
  the current dialog implementation is Windows-only.

## Host acceptance — 2026-11-30

User confirmed the previously listed host checks are complete:

- [x] Cross-modulation and unison sound/playability checks (B13).
- [x] Reverb character, stereo crossfeed and Width checks (B10).
- [x] Modulation routing and host checks (B5).
- [x] Post-ADAA performance checks: the user reports substantially lower
  CPU/GPU load in the CLAP setup. This records host observations; it does
  not attribute the GPU improvement specifically to ADAA.

## Source checks

Pull requests are checked by Forgejo CI on the internal server: whitespace
checks, formatting, and Clippy with warnings denied. Docs- and config-only
changes skip the Rust checks. There is no GitHub Actions workflow.

For the same local commands and the Windows test stack setting, see
[Build](README.md#build). CLAP host validation remains a separate check;
use `validate-clap.ps1` with a validator containing the preset-discovery
mutex fix described in the README.

## Working conventions

- Work on a feature branch in place; commits use English imperative.
- Keep untagged development versions marked Unreleased in CHANGELOG.md.
- Local `docs/`, `AGENTS.md`, and `.superpowers/` stay ignored and untracked.
  They are not part of the public mirror. Git history preserves past tracked
  project status; local planning needs a separate backup.
- Advertise CLAP features only when implemented. No release publishing,
  additional plugin formats, or framework API changes as part of mirror prep.
