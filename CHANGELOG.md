# Changelog

User-visible changes are recorded here, newest version first.
Entries for 0.1.1 and 0.1.2 were reconstructed from Git history and corrected
against the versions distributed by the maintainer. Release dates are omitted.

## 0.1.9 — Unreleased

### Changed

- Adopt AURA 0.17.0 from crates.io. CHUNKED process splits are opt-in
  (`chunk = true` on Arp On only). Bitwig `PARAM_MOD` no longer 1-sample-chunks
  `process()`.

### Fixed

- Let playhead-synced modulation advance at host BPM while transport is stopped,
  allowing sequence previews from held notes.
- Preserve MIDI note gates alongside native expression events so Note Off is not
  lost in direct playback or the internal arpeggiator.
- Show Forward, Backward, and Pendulum in the step mode hover display while
  retaining arrows on the button.

## 0.1.8

### Added

- PHASE control for normal unison start phases, with bounded RND variation.
  Both controls apply on the next note; legato and Supersaw retain their existing
  phase behavior. Defaults preserve the previous sound.

## 0.1.7

Beta build shared with testers.

### Added

- Full-table CLAP param indication sync: every `helmira_controls` stem pushes
  host mapping/automation bits into editor props. Amber rims on indication-capable
  widgets (LxKnob, DragValue, Filter bars, ADSR stage bars). Toggles, cycles,
  wave/step grids, and matrix slots stay host-mappable without dedicated rim chrome.
  No plugin-side MIDI Learn; mapping stays host-owned (Bitwig, REAPER, FL Studio).

### Changed

- Adopt AURA 0.16.0 from crates.io. Default UI backend stays wgpu via a plugin
  `backend-wgpu` feature; optional `backend-gl` matches the AURA 0.16 dual-ship
  contract. Local packaging builds both CLAPs into one zip (`Helmira.clap` and
  `Helmira-gl.clap`). Parameter IDs, host-state envelope, and DSP algorithms are
  unchanged.

## 0.1.6

Beta build already shared with testers. Later indication work landed in 0.1.7.

### Added

- Two-column preset browser with category navigation, case-insensitive name
  search, an empty-result state, and independent category selection when saving.
  Custom categories remain supported.
- Recursive discovery of native v3 presets in the user preset directory,
  including separate sound packs. Designer and relative path distinguish
  duplicate names. Scan skips files larger than 1 MiB, folders deeper than
  eight levels, extra files after 512 patches, and unreadable or invalid files.

### Changed

- Embed only Init in the plugin and CLAP factory discovery. Move the five
  existing example sounds into a separate Starter Pack with musical categories;
  local packaging produces a separate preset zip. Host project state is unchanged.
- Adopt AURA 0.15.0 from crates.io and raise the minimum Rust version to 1.95.
- Add Windows source checks for the public code mirror.
- Include the original OFL license texts for the bundled Noto Sans and Selawik fonts.

### Fixed

- Save user presets through a complete temporary file before replacing an existing patch; failed replacement keeps the previous file intact.
- Update the locked Slint build dependency `url` to 2.5.9 for RUSTSEC-2026-0592.

## 0.1.5

### Changed

- Run every voice filter path at host rate. Drive/Tanh and cascade interstage use Helmira 1st-order ADAA; Moog uses AURA stage-3 ADAA. Drop the 2× FIR oversampler. Hoist filter coefficients once per sample and cache brightness shelf coeffs.
- Drop per-sample `flush_denormal` in delay/reverb (AURA FTZ/DAZ at callback edge) and cache reverb size/time/damping so steady patches skip comb coeff rebuilds.

## 0.1.4

### Fixed

- Label free-running rate controls consistently as Free (Hz), including mode buttons, displayed values and tooltips, so increasing frequency clearly means faster operation.
- Correct ARP Up/Down traversal and preserve the next step while editing held chords.
- Apply sustain to ARP input notes while generated steps retain their gate lengths. Preserve overlapping CLAP note owners, scoped choke and wildcard note-offs.
- Keep ARP processing awake during gate gaps and drain bounded event batches without dropping steps in large audio blocks.
- Report ARP NOTE_END only for original host input owners; stop scoped steps and their octave-transposed release tails immediately on choke.

### Added

- Credit Matt Tytel's Helm below the logo-menu zoom choices, with a link to the original Helm website.
- Delay L/R step counts (1–16) with a shared musical unit, including odd ratios such as 3:4 and 5:7. Existing patches retain their times with default count 1; Free mode remains independent Hz. The compact delay menu offers Free (Hz) and Tempo.
- Independent left/right delay rates with compact L/R time fields and shared sync. Spread fine-tunes each channel's time; older host sessions initialize the right time from the left.
- Reverb Width (0–150%, default 100%) controls only the wet stereo image with smoothing. Fixed 75/25 input crossfeed excites both hall tanks from either side; centered input retains the existing response, while hard-panned and wide stereo patches gain cross-channel hall reflections.
- Per-envelope Attack/Decay/Release shape controls (−1…+1, default linear) for Amp, Filter, and Mod. Convex starts slow; concave starts fast. Graph path follows DSP. Legacy state without the new IDs stays linear.
- Steiner-Parker filter engine (SAL) beside SVF and MG. Blend stays live LP/BP/HP; Style and Shelf stay SVF-only. Engine ID 207 now covers 0…2.
- Five CLAP remote-control pages (Osc, Filter, Env, Mod, FX) with stable page IDs 1–5. Hosts that already generate pages from param groups keep those unless they honor the override.
- Per-note ParamMod on Filter Blend (146), Poly LFO Amp (37), and Poly LFO Frequency (38).
- Live LFO phase needles and step-sequencer current-step highlight in the editor.
- 2× oversampling on the voice filter path (Drive, DSC, SVF/MG/SAL/SH) via AURA `Oversampler2x`. Filter-off stays at host rate. Conversion delay is about 63 samples and is not reported as plugin latency.

### Changed

- Use `.helmira` v3 exclusively for factory and user presets. Versions 1 and 2 are obsolete and rejected, with no conversion support. Save only parameter values that differ from defaults; omit license, change notes, and the legacy modulation flag. All v3 presets use current modulation behavior, including presets saved from older host sessions. Host-state compatibility remains separate.
- Add editable Designer and category fields to the preset browser.
- Remove Helm `.helm` import and export; shared patches use `.helmira` only.
- Use Slint `=1.19.1`, following the AURA baseline.
- Process Stutter and Formant independently on both channels so Unison Spread passes through both effects. Existing stereo patches now receive wet side processing; mono timing and the Formant gain law are preserved.
- Widen Filter Engine (ID 207) from 0–1 to 0–2 so SAL can sit beside SVF and MG. Saved plain values 0/1 stay SVF/MG. Hosts that store this parameter as independent normalized automation will map old 100% (MG) onto SAL.

## 0.1.3

### Added

- Selectable Moog ladder filter engine (MG) alongside SVF, using the existing cutoff, resonance, drive, and soft-clip controls. Engine selection is saved in plugin state.

### Fixed

- Center the filter header's ON button, FILTER title, and engine selector as a group, matching the other sections.
- Use Helm-style fixed attack, decay, and release display ranges for envelope graphs. Short envelopes now end before the right edge; graph handles follow the same scale.
- Compensate the Moog ladder filter's resonance-dependent level loss for a closer volume match when switching from SVF.
- Align arpeggiator labels and controls in a shared grid, keeping frequency and sync together.
- Center the velocity tracking knob beneath its label.
- Correct the Formant XY corner labels to match the existing vowel mapping, preserving the sound of saved coordinates.
- Calibrate modulation depth spans and live markers to each destination's DSP scale, including nonlinear envelope/rate controls and legacy presets.
- Remove the artificial EQ lift when enabling filter soft clip; show input Drive gain in shelf responses and explain DSC saturation in the graph tooltip.

## 0.1.2

### Changed

- Limit Stereo Width to 0–150%, with smoothing for live adjustments. Previously saved values above 150% remain loadable and are clamped.
- Apply Width before Mono Floor, so bass can remain mono after widening.
- Update bundled factory presets to the corrected envelope and modulation scaling introduced in 0.1.1.
- Show tuning values in cents, align modulation source badges, and display the editor version from Cargo metadata.
- Use a numeric button for arpeggiator octaves; discrete drag controls support left-click increment and right-click decrement.
- Remove the WGPU suffix from local package names.

### Fixed

- Include sustain-held notes when enabling the arpeggiator.
- Correct step-frequency modulation scaling and display unipolar modulation spans.
- Repair ADSR graph geometry so long decay stages keep handles and segments in order.
- Restore preset-save clicks by placing the browser in a window overlay; saving a same-named user preset overwrites it with status feedback.
- Preserve stereo voices through the filter and correct unison pan distribution.
- Smooth filter and unison controls during live adjustments.

## 0.1.1

### Added

- Stereo Width control after reverb, initially covering 0–200% with 100% as the default.
- Versioned plugin state and native preset v2, preserving legacy modulation behavior when loading and resaving older state or presets.

### Changed

- Extend envelope times to 0–16 seconds with Helm-style quadratic control taper and modulation in the square-root domain.
- Extend LFO rates to 1/128–64 Hz and step rates to 0.01–64 steps per second, with logarithmic taper and octave-domain modulation.
- Convert Helm envelope times and modulation amounts into the corrected control domains during import.
- Show rate and time readouts in Hz or milliseconds and filter cutoff in Hz; group velocity tracking, Width, and Mono Floor in the performance row.

### Compatibility

- Existing plain automation values retain their meaning. Host-owned normalized automation may need remapping after the range and taper changes.
- Older Helmira builds cannot load the new state and preset formats.
