//! Helmira CLAP instrument. Osc1/2 with Helm-style unison, sub, colored noise,
//! oscillator feedback, envelopes, per-voice poly LFO, and two global mono
//! LFOs. Ten modulation sources feed sixteen host-automatable routes; empty
//! route amounts preserve the dry mix. Per-voice SVF filter, stutter, formant,
//! distortion→delay→DC→reverb bus, unison spread, velocity tracking, and a
//! product-local mono arpeggiator are live.
//! Not Helm-identical.

use std::sync::Arc;
use std::sync::atomic::{AtomicU8, AtomicU32, Ordering};

use aura::prelude::*;

mod adsr_shape;
pub(crate) mod arp;
mod controls;
mod editor;
mod file_dialog;
mod fx_bus;
mod preset;
mod preset_browser;
mod state;
mod voice;

const INDICATION_SLOTS: usize = 256;

struct ParamIndicationStore([AtomicU8; INDICATION_SLOTS]);

impl Default for ParamIndicationStore {
    fn default() -> Self {
        Self(std::array::from_fn(|_| AtomicU8::new(0)))
    }
}

#[derive(Params)]
pub struct HelmiraParams {
    #[skip]
    pub(crate) legacy_modulation: std::sync::atomic::AtomicBool,
    // Reserved output scaler. Not Helm `volume` (quadratic 0..1.4143, default 0.707).
    #[param(
        id = 1,
        name = "Master",
        range = "linear(0, 1)",
        default = 0.8,
        flags = "automatable | modulatable | modulatable_per_note"
    )]
    pub master: FloatParam,

    #[skip]
    pub(crate) output_tap: AudioTap,
    #[skip]
    pub(crate) output_peak_l: std::sync::atomic::AtomicU32,
    #[skip]
    pub(crate) output_peak_r: std::sync::atomic::AtomicU32,
    #[skip]
    pub(crate) mod_source_display: [AtomicU32; 14],
    #[skip]
    pub(crate) playhead_poly_lfo: AtomicU32,
    #[skip]
    pub(crate) playhead_mono_lfo1: AtomicU32,
    #[skip]
    pub(crate) playhead_mono_lfo2: AtomicU32,
    #[skip]
    pub(crate) playhead_step: AtomicU32,
    #[skip]
    indication: ParamIndicationStore,

    #[param(
        id = 189,
        name = "Mono Floor",
        range = "linear(0, 300)",
        default = 0.0,
        unit = "Hz"
    )]
    pub mono_floor: FloatParam,

    // House: Equilibrium band widths 0…150%; Meridian global width 0…200%.
    // Helmira ship range = 0…150% (0=mono, 100=passthrough, 150=+50% side).
    #[param(
        id = 206,
        name = "Width",
        range = "linear(0, 150)",
        default = 100.0,
        unit = "%",
        smooth = "exp(10)"
    )]
    pub width: FloatParam,

    #[param(
        id = 2,
        name = "Amp Attack",
        range = "skewed(0, 16, 0.5)",
        default = 0.011999957025,
        unit = "s"
    )]
    pub amp_attack: FloatParam,

    #[param(
        id = 3,
        name = "Amp Decay",
        range = "skewed(0, 16, 0.5)",
        default = 2.25,
        unit = "s"
    )]
    pub amp_decay: FloatParam,

    #[param(id = 4, name = "Amp Sustain", range = "linear(0, 1)", default = 1.0)]
    pub amp_sustain: FloatParam,

    #[param(
        id = 5,
        name = "Amp Release",
        range = "skewed(0, 16, 0.5)",
        default = 0.09,
        unit = "s"
    )]
    pub amp_release: FloatParam,

    // Helm stores quadratic volume; DSP gain x² is applied in the oscillator mix.
    #[param(
        id = 6,
        name = "Osc 1 Volume",
        range = "linear(0, 1)",
        default = 0.5477225575,
        flags = "automatable | modulatable | modulatable_per_note"
    )]
    pub osc_1_volume: FloatParam,

    #[param(
        id = 7,
        name = "Osc 1 Transpose",
        range = "linear(-48, 48)",
        default = 0.0,
        unit = "st",
        flags = "automatable | modulatable | modulatable_per_note"
    )]
    pub osc_1_transpose: FloatParam,

    #[param(
        id = 8,
        name = "Osc 1 Tune",
        range = "linear(-1, 1)",
        default = 0.0,
        unit = "st"
    )]
    pub osc_1_tune: FloatParam,

    #[param(
        id = 9,
        name = "Osc 1 Waveform",
        range = "linear(0, 12)",
        default = 4.0
    )]
    pub osc_1_waveform: FloatParam,

    #[param(
        id = 10,
        name = "Osc 2 Volume",
        range = "linear(0, 1)",
        default = 0.5477225575,
        flags = "automatable | modulatable | modulatable_per_note"
    )]
    pub osc_2_volume: FloatParam,

    #[param(
        id = 11,
        name = "Osc 2 Transpose",
        range = "linear(-48, 48)",
        default = 0.0,
        unit = "st",
        flags = "automatable | modulatable | modulatable_per_note"
    )]
    pub osc_2_transpose: FloatParam,

    #[param(
        id = 12,
        name = "Osc 2 Tune",
        range = "linear(-1, 1)",
        default = 0.0,
        unit = "st"
    )]
    pub osc_2_tune: FloatParam,

    #[param(
        id = 13,
        name = "Osc 2 Waveform",
        range = "linear(0, 12)",
        default = 4.0
    )]
    pub osc_2_waveform: FloatParam,

    // Helm stores quadratic volume; DSP gain x² is applied in the oscillator mix.
    #[param(id = 14, name = "Sub Volume", range = "linear(0, 1)", default = 0.0)]
    pub sub_volume: FloatParam,

    #[param(id = 15, name = "Sub Waveform", range = "linear(0, 10)", default = 2.0)]
    pub sub_waveform: FloatParam,

    #[param(id = 16, name = "Sub Octave", range = "linear(0, 1)", default = 0.0)]
    pub sub_octave: FloatParam,

    // Helm stores quadratic volume; DSP gain x² is applied in the oscillator mix.
    #[param(id = 17, name = "Noise Volume", range = "linear(0, 1)", default = 0.0)]
    pub noise_volume: FloatParam,

    // Helm raw value 0–0.5; UI displays ×200, DSP uses the raw value.
    #[param(id = 18, name = "Cross Mod", range = "linear(0, 0.5)", default = 0.0)]
    pub cross_modulation: FloatParam,

    #[param(
        id = 222,
        name = "Unison Phase",
        range = "linear(0, 1)",
        default = 0.0,
        flags = "automatable"
    )]
    pub unison_phase: FloatParam,

    #[param(
        id = 223,
        name = "Unison Phase Random",
        range = "linear(0, 1)",
        default = 0.0,
        flags = "automatable"
    )]
    pub unison_phase_random: FloatParam,

    // Helm raw value −1…1; UI displays ×100, DSP uses the raw value.
    #[param(id = 19, name = "Feedback Amt", range = "linear(-1, 1)", default = 0.0)]
    pub osc_feedback_amount: FloatParam,

    #[param(
        id = 20,
        name = "Feedback Trans",
        range = "linear(-24, 24)",
        default = 0.0,
        unit = "st"
    )]
    pub osc_feedback_transpose: FloatParam,

    #[param(
        id = 21,
        name = "Feedback Tune",
        range = "linear(-1, 1)",
        default = 0.0,
        unit = "st"
    )]
    pub osc_feedback_tune: FloatParam,

    #[param(
        id = 22,
        name = "Osc 1 Uni Voices",
        range = "linear(1, 15)",
        default = 1.0
    )]
    pub osc_1_unison_voices: FloatParam,

    // AURA has no cents unit; raw values are cents and README documents the scale.
    #[param(
        id = 23,
        name = "Osc 1 Uni Detune",
        range = "linear(0, 100)",
        default = 10.0
    )]
    pub osc_1_unison_detune: FloatParam,

    #[param(
        id = 24,
        name = "Osc 1 Harmonize",
        range = "linear(0, 1)",
        default = 0.0
    )]
    pub unison_1_harmonize: FloatParam,

    #[param(
        id = 25,
        name = "Osc 2 Uni Voices",
        range = "linear(1, 15)",
        default = 1.0
    )]
    pub osc_2_unison_voices: FloatParam,

    #[param(
        id = 26,
        name = "Osc 2 Uni Detune",
        range = "linear(0, 100)",
        default = 10.0
    )]
    pub osc_2_unison_detune: FloatParam,

    #[param(
        id = 27,
        name = "Osc 2 Harmonize",
        range = "linear(0, 1)",
        default = 0.0
    )]
    pub unison_2_harmonize: FloatParam,

    #[param(
        id = 28,
        name = "Mod Attack",
        range = "skewed(0, 16, 0.5)",
        default = 0.0,
        unit = "s"
    )]
    pub mod_attack: FloatParam,

    #[param(
        id = 29,
        name = "Mod Decay",
        range = "skewed(0, 16, 0.5)",
        default = 2.25,
        unit = "s"
    )]
    pub mod_decay: FloatParam,

    #[param(id = 30, name = "Mod Sustain", range = "linear(0, 1)", default = 0.5)]
    pub mod_sustain: FloatParam,

    #[param(
        id = 31,
        name = "Mod Release",
        range = "skewed(0, 16, 0.5)",
        default = 2.25,
        unit = "s"
    )]
    pub mod_release: FloatParam,

    #[param(
        id = 32,
        name = "Fil Attack",
        range = "skewed(0, 16, 0.5)",
        default = 0.0,
        unit = "s"
    )]
    pub fil_attack: FloatParam,

    #[param(
        id = 33,
        name = "Fil Decay",
        range = "skewed(0, 16, 0.5)",
        default = 2.25,
        unit = "s"
    )]
    pub fil_decay: FloatParam,

    #[param(id = 34, name = "Fil Sustain", range = "linear(0, 1)", default = 0.5)]
    pub fil_sustain: FloatParam,

    #[param(
        id = 35,
        name = "Fil Release",
        range = "skewed(0, 16, 0.5)",
        default = 2.25,
        unit = "s"
    )]
    pub fil_release: FloatParam,

    // Filter cutoff depth is applied in the 4a voice path.
    #[param(
        id = 36,
        name = "Fil Env Depth",
        range = "linear(-128, 128)",
        default = 0.0,
        unit = "st",
        flags = "automatable | modulatable | modulatable_per_note"
    )]
    pub fil_env_depth: FloatParam,

    #[param(
        id = 37,
        name = "Poly LFO Amp",
        range = "linear(-1, 1)",
        default = 1.0,
        flags = "automatable | modulatable | modulatable_per_note"
    )]
    pub poly_lfo_amplitude: FloatParam,

    #[param(
        id = 38,
        name = "Poly LFO Frequency",
        range = "log(0.0078125, 64)",
        default = 2.0,
        unit = "Hz",
        flags = "automatable | modulatable | modulatable_per_note"
    )]
    pub poly_lfo_frequency: FloatParam,

    #[param(
        id = 39,
        name = "Poly LFO Waveform",
        range = "linear(0, 12)",
        default = 0.0
    )]
    pub poly_lfo_waveform: FloatParam,

    #[param(id = 40, name = "Poly LFO Sync", range = "linear(0, 3)", default = 1.0)]
    pub poly_lfo_sync: FloatParam,

    #[param(
        id = 41,
        name = "Poly LFO Tempo",
        range = "linear(0, 11)",
        default = 7.0
    )]
    pub poly_lfo_tempo: FloatParam,

    #[param(
        id = 42,
        name = "Mono LFO 1 Amp",
        range = "linear(-1, 1)",
        default = 1.0
    )]
    pub mono_lfo_1_amplitude: FloatParam,

    #[param(
        id = 43,
        name = "Mono LFO 1 Frequency",
        range = "log(0.0078125, 64)",
        default = 2.0,
        unit = "Hz"
    )]
    pub mono_lfo_1_frequency: FloatParam,

    #[param(
        id = 44,
        name = "Mono LFO 1 Waveform",
        range = "linear(0, 12)",
        default = 0.0
    )]
    pub mono_lfo_1_waveform: FloatParam,

    #[param(
        id = 45,
        name = "Mono LFO 1 Sync",
        range = "linear(0, 3)",
        default = 1.0
    )]
    pub mono_lfo_1_sync: FloatParam,

    #[param(
        id = 46,
        name = "Mono LFO 1 Tempo",
        range = "linear(0, 11)",
        default = 6.0
    )]
    pub mono_lfo_1_tempo: FloatParam,

    #[param(
        id = 47,
        name = "Mono LFO 1 Retrigger",
        range = "linear(0, 2)",
        default = 2.0
    )]
    pub mono_lfo_1_retrigger: FloatParam,

    #[param(
        id = 48,
        name = "Mono LFO 2 Amp",
        range = "linear(-1, 1)",
        default = 1.0
    )]
    pub mono_lfo_2_amplitude: FloatParam,

    #[param(
        id = 49,
        name = "Mono LFO 2 Frequency",
        range = "log(0.0078125, 64)",
        default = 2.0,
        unit = "Hz"
    )]
    pub mono_lfo_2_frequency: FloatParam,

    #[param(
        id = 50,
        name = "Mono LFO 2 Waveform",
        range = "linear(0, 12)",
        default = 0.0
    )]
    pub mono_lfo_2_waveform: FloatParam,

    #[param(
        id = 51,
        name = "Mono LFO 2 Sync",
        range = "linear(0, 3)",
        default = 1.0
    )]
    pub mono_lfo_2_sync: FloatParam,

    #[param(
        id = 52,
        name = "Mono LFO 2 Tempo",
        range = "linear(0, 11)",
        default = 7.0
    )]
    pub mono_lfo_2_tempo: FloatParam,

    #[param(
        id = 53,
        name = "Mono LFO 2 Retrigger",
        range = "linear(0, 2)",
        default = 2.0
    )]
    pub mono_lfo_2_retrigger: FloatParam,
    #[param(id = 54, name = "Route 1 Src", range = "linear(0, 13)", default = 0.0)]
    pub route_1_src: FloatParam,
    #[param(id = 55, name = "Route 1 Dst", range = "linear(0, 85)", default = 0.0)]
    pub route_1_dst: FloatParam,
    #[param(
        id = 56,
        name = "Route 1 Amount",
        range = "linear(-1, 1)",
        default = 0.0
    )]
    pub route_1_amount: FloatParam,
    #[param(id = 57, name = "Route 2 Src", range = "linear(0, 13)", default = 0.0)]
    pub route_2_src: FloatParam,
    #[param(id = 58, name = "Route 2 Dst", range = "linear(0, 85)", default = 0.0)]
    pub route_2_dst: FloatParam,
    #[param(
        id = 59,
        name = "Route 2 Amount",
        range = "linear(-1, 1)",
        default = 0.0
    )]
    pub route_2_amount: FloatParam,
    #[param(id = 60, name = "Route 3 Src", range = "linear(0, 13)", default = 0.0)]
    pub route_3_src: FloatParam,
    #[param(id = 61, name = "Route 3 Dst", range = "linear(0, 85)", default = 0.0)]
    pub route_3_dst: FloatParam,
    #[param(
        id = 62,
        name = "Route 3 Amount",
        range = "linear(-1, 1)",
        default = 0.0
    )]
    pub route_3_amount: FloatParam,
    #[param(id = 63, name = "Route 4 Src", range = "linear(0, 13)", default = 0.0)]
    pub route_4_src: FloatParam,
    #[param(id = 64, name = "Route 4 Dst", range = "linear(0, 85)", default = 0.0)]
    pub route_4_dst: FloatParam,
    #[param(
        id = 65,
        name = "Route 4 Amount",
        range = "linear(-1, 1)",
        default = 0.0
    )]
    pub route_4_amount: FloatParam,
    #[param(id = 66, name = "Route 5 Src", range = "linear(0, 13)", default = 0.0)]
    pub route_5_src: FloatParam,
    #[param(id = 67, name = "Route 5 Dst", range = "linear(0, 85)", default = 0.0)]
    pub route_5_dst: FloatParam,
    #[param(
        id = 68,
        name = "Route 5 Amount",
        range = "linear(-1, 1)",
        default = 0.0
    )]
    pub route_5_amount: FloatParam,
    #[param(id = 69, name = "Route 6 Src", range = "linear(0, 13)", default = 0.0)]
    pub route_6_src: FloatParam,
    #[param(id = 70, name = "Route 6 Dst", range = "linear(0, 85)", default = 0.0)]
    pub route_6_dst: FloatParam,
    #[param(
        id = 71,
        name = "Route 6 Amount",
        range = "linear(-1, 1)",
        default = 0.0
    )]
    pub route_6_amount: FloatParam,
    #[param(id = 72, name = "Route 7 Src", range = "linear(0, 13)", default = 0.0)]
    pub route_7_src: FloatParam,
    #[param(id = 73, name = "Route 7 Dst", range = "linear(0, 85)", default = 0.0)]
    pub route_7_dst: FloatParam,
    #[param(
        id = 74,
        name = "Route 7 Amount",
        range = "linear(-1, 1)",
        default = 0.0
    )]
    pub route_7_amount: FloatParam,
    #[param(id = 75, name = "Route 8 Src", range = "linear(0, 13)", default = 0.0)]
    pub route_8_src: FloatParam,
    #[param(id = 76, name = "Route 8 Dst", range = "linear(0, 85)", default = 0.0)]
    pub route_8_dst: FloatParam,
    #[param(
        id = 77,
        name = "Route 8 Amount",
        range = "linear(-1, 1)",
        default = 0.0
    )]
    pub route_8_amount: FloatParam,
    #[param(id = 78, name = "Route 9 Src", range = "linear(0, 13)", default = 0.0)]
    pub route_9_src: FloatParam,
    #[param(id = 79, name = "Route 9 Dst", range = "linear(0, 85)", default = 0.0)]
    pub route_9_dst: FloatParam,
    #[param(
        id = 80,
        name = "Route 9 Amount",
        range = "linear(-1, 1)",
        default = 0.0
    )]
    pub route_9_amount: FloatParam,
    #[param(id = 81, name = "Route 10 Src", range = "linear(0, 13)", default = 0.0)]
    pub route_10_src: FloatParam,
    #[param(id = 82, name = "Route 10 Dst", range = "linear(0, 85)", default = 0.0)]
    pub route_10_dst: FloatParam,
    #[param(
        id = 83,
        name = "Route 10 Amount",
        range = "linear(-1, 1)",
        default = 0.0
    )]
    pub route_10_amount: FloatParam,
    #[param(id = 84, name = "Route 11 Src", range = "linear(0, 13)", default = 0.0)]
    pub route_11_src: FloatParam,
    #[param(id = 85, name = "Route 11 Dst", range = "linear(0, 85)", default = 0.0)]
    pub route_11_dst: FloatParam,
    #[param(
        id = 86,
        name = "Route 11 Amount",
        range = "linear(-1, 1)",
        default = 0.0
    )]
    pub route_11_amount: FloatParam,
    #[param(id = 87, name = "Route 12 Src", range = "linear(0, 13)", default = 0.0)]
    pub route_12_src: FloatParam,
    #[param(id = 88, name = "Route 12 Dst", range = "linear(0, 85)", default = 0.0)]
    pub route_12_dst: FloatParam,
    #[param(
        id = 89,
        name = "Route 12 Amount",
        range = "linear(-1, 1)",
        default = 0.0
    )]
    pub route_12_amount: FloatParam,
    #[param(id = 90, name = "Route 13 Src", range = "linear(0, 13)", default = 0.0)]
    pub route_13_src: FloatParam,
    #[param(id = 91, name = "Route 13 Dst", range = "linear(0, 85)", default = 0.0)]
    pub route_13_dst: FloatParam,
    #[param(
        id = 92,
        name = "Route 13 Amount",
        range = "linear(-1, 1)",
        default = 0.0
    )]
    pub route_13_amount: FloatParam,
    #[param(id = 93, name = "Route 14 Src", range = "linear(0, 13)", default = 0.0)]
    pub route_14_src: FloatParam,
    #[param(id = 94, name = "Route 14 Dst", range = "linear(0, 85)", default = 0.0)]
    pub route_14_dst: FloatParam,
    #[param(
        id = 95,
        name = "Route 14 Amount",
        range = "linear(-1, 1)",
        default = 0.0
    )]
    pub route_14_amount: FloatParam,
    #[param(id = 96, name = "Route 15 Src", range = "linear(0, 13)", default = 0.0)]
    pub route_15_src: FloatParam,
    #[param(id = 97, name = "Route 15 Dst", range = "linear(0, 85)", default = 0.0)]
    pub route_15_dst: FloatParam,
    #[param(
        id = 98,
        name = "Route 15 Amount",
        range = "linear(-1, 1)",
        default = 0.0
    )]
    pub route_15_amount: FloatParam,
    #[param(id = 99, name = "Route 16 Src", range = "linear(0, 13)", default = 0.0)]
    pub route_16_src: FloatParam,
    #[param(
        id = 100,
        name = "Route 16 Dst",
        range = "linear(0, 85)",
        default = 0.0
    )]
    pub route_16_dst: FloatParam,
    #[param(
        id = 101,
        name = "Route 16 Amount",
        range = "linear(-1, 1)",
        default = 0.0
    )]
    pub route_16_amount: FloatParam,

    #[param(
        id = 102,
        name = "Smooth Random Amp",
        range = "linear(-1, 1)",
        default = 1.0
    )]
    pub smooth_random_amplitude: FloatParam,

    #[param(
        id = 103,
        name = "Smooth Random Smooth",
        range = "linear(0, 0.999)",
        default = 0.9
    )]
    pub smooth_random_smoothing: FloatParam,

    #[param(
        id = 193,
        name = "Smooth Random Rate",
        range = "linear(0.01, 20)",
        default = 1.0,
        unit = "Hz"
    )]
    pub smooth_random_rate: FloatParam,
    #[param(
        id = 194,
        name = "Smooth Random Sync",
        range = "linear(0, 3)",
        default = 0.0
    )]
    pub smooth_random_sync: FloatParam,
    #[param(
        id = 195,
        name = "Smooth Random Tempo",
        range = "linear(0, 12)",
        default = 7.0
    )]
    pub smooth_random_tempo: FloatParam,

    #[param(id = 104, name = "Num Steps", range = "linear(1, 32)", default = 8.0)]
    pub step_seq_num_steps: FloatParam,
    #[param(
        id = 105,
        name = "Step Rate",
        range = "log(0.01, 64)",
        default = 4.0,
        unit = "Hz"
    )]
    pub step_seq_rate: FloatParam,
    #[param(id = 106, name = "Step Sync", range = "linear(0, 3)", default = 1.0)]
    pub step_seq_sync: FloatParam,
    #[param(id = 107, name = "Step Tempo", range = "linear(0, 11)", default = 7.0)]
    pub step_seq_tempo: FloatParam,
    #[param(
        id = 108,
        name = "Step Retrigger",
        range = "linear(0, 2)",
        default = 2.0
    )]
    pub step_seq_retrigger: FloatParam,
    #[param(
        id = 109,
        name = "Step Smooth",
        range = "linear(0, 0.5)",
        default = 0.0
    )]
    pub step_seq_smooth: FloatParam,
    // 0 Forward / 1 Backward / 2 Pendulum bounce. Random play-order left out —
    // Smooth Random already covers noise motion; seq value-jitter is a later slice.
    #[param(
        id = 191,
        name = "Step Play Mode",
        range = "linear(0, 2)",
        default = 0.0
    )]
    pub step_seq_play_mode: FloatParam,
    #[param(id = 110, name = "Step 1", range = "linear(-1, 1)", default = 0.0)]
    pub step_seq_00: FloatParam,
    #[param(id = 111, name = "Step 2", range = "linear(-1, 1)", default = 0.0)]
    pub step_seq_01: FloatParam,
    #[param(id = 112, name = "Step 3", range = "linear(-1, 1)", default = 0.0)]
    pub step_seq_02: FloatParam,
    #[param(id = 113, name = "Step 4", range = "linear(-1, 1)", default = 0.0)]
    pub step_seq_03: FloatParam,
    #[param(id = 114, name = "Step 5", range = "linear(-1, 1)", default = 0.0)]
    pub step_seq_04: FloatParam,
    #[param(id = 115, name = "Step 6", range = "linear(-1, 1)", default = 0.0)]
    pub step_seq_05: FloatParam,
    #[param(id = 116, name = "Step 7", range = "linear(-1, 1)", default = 0.0)]
    pub step_seq_06: FloatParam,
    #[param(id = 117, name = "Step 8", range = "linear(-1, 1)", default = 0.0)]
    pub step_seq_07: FloatParam,
    #[param(id = 118, name = "Step 9", range = "linear(-1, 1)", default = 0.0)]
    pub step_seq_08: FloatParam,
    #[param(id = 119, name = "Step 10", range = "linear(-1, 1)", default = 0.0)]
    pub step_seq_09: FloatParam,
    #[param(id = 120, name = "Step 11", range = "linear(-1, 1)", default = 0.0)]
    pub step_seq_10: FloatParam,
    #[param(id = 121, name = "Step 12", range = "linear(-1, 1)", default = 0.0)]
    pub step_seq_11: FloatParam,
    #[param(id = 122, name = "Step 13", range = "linear(-1, 1)", default = 0.0)]
    pub step_seq_12: FloatParam,
    #[param(id = 123, name = "Step 14", range = "linear(-1, 1)", default = 0.0)]
    pub step_seq_13: FloatParam,
    #[param(id = 124, name = "Step 15", range = "linear(-1, 1)", default = 0.0)]
    pub step_seq_14: FloatParam,
    #[param(id = 125, name = "Step 16", range = "linear(-1, 1)", default = 0.0)]
    pub step_seq_15: FloatParam,
    #[param(id = 126, name = "Step 17", range = "linear(-1, 1)", default = 0.0)]
    pub step_seq_16: FloatParam,
    #[param(id = 127, name = "Step 18", range = "linear(-1, 1)", default = 0.0)]
    pub step_seq_17: FloatParam,
    #[param(id = 128, name = "Step 19", range = "linear(-1, 1)", default = 0.0)]
    pub step_seq_18: FloatParam,
    #[param(id = 129, name = "Step 20", range = "linear(-1, 1)", default = 0.0)]
    pub step_seq_19: FloatParam,
    #[param(id = 130, name = "Step 21", range = "linear(-1, 1)", default = 0.0)]
    pub step_seq_20: FloatParam,
    #[param(id = 131, name = "Step 22", range = "linear(-1, 1)", default = 0.0)]
    pub step_seq_21: FloatParam,
    #[param(id = 132, name = "Step 23", range = "linear(-1, 1)", default = 0.0)]
    pub step_seq_22: FloatParam,
    #[param(id = 133, name = "Step 24", range = "linear(-1, 1)", default = 0.0)]
    pub step_seq_23: FloatParam,
    #[param(id = 134, name = "Step 25", range = "linear(-1, 1)", default = 0.0)]
    pub step_seq_24: FloatParam,
    #[param(id = 135, name = "Step 26", range = "linear(-1, 1)", default = 0.0)]
    pub step_seq_25: FloatParam,
    #[param(id = 136, name = "Step 27", range = "linear(-1, 1)", default = 0.0)]
    pub step_seq_26: FloatParam,
    #[param(id = 137, name = "Step 28", range = "linear(-1, 1)", default = 0.0)]
    pub step_seq_27: FloatParam,
    #[param(id = 138, name = "Step 29", range = "linear(-1, 1)", default = 0.0)]
    pub step_seq_28: FloatParam,
    #[param(id = 139, name = "Step 30", range = "linear(-1, 1)", default = 0.0)]
    pub step_seq_29: FloatParam,
    #[param(id = 140, name = "Step 31", range = "linear(-1, 1)", default = 0.0)]
    pub step_seq_30: FloatParam,
    #[param(id = 141, name = "Step 32", range = "linear(-1, 1)", default = 0.0)]
    pub step_seq_31: FloatParam,

    #[param(id = 142, name = "Filter On", range = "linear(0, 1)", default = 0.0)]
    pub filter_on: FloatParam,
    #[param(
        id = 143,
        name = "Cutoff",
        range = "linear(28, 127)",
        default = 80.0,
        flags = "automatable | modulatable | modulatable_per_note"
    )]
    pub cutoff: FloatParam,
    #[param(
        id = 144,
        name = "Resonance",
        range = "linear(0, 1)",
        default = 0.5,
        flags = "automatable | modulatable | modulatable_per_note"
    )]
    pub resonance: FloatParam,
    #[param(id = 145, name = "Keytrack", range = "linear(-1, 1)", default = 0.0)]
    pub keytrack: FloatParam,
    #[param(
        id = 146,
        name = "Filter Blend",
        range = "linear(0, 2)",
        default = 0.0,
        flags = "automatable | modulatable | modulatable_per_note"
    )]
    pub filter_blend: FloatParam,
    #[param(
        id = 147,
        name = "Filter Drive",
        range = "linear(-12, 20)",
        default = 0.0,
        unit = "dB",
        flags = "automatable | modulatable | modulatable_per_note"
    )]
    pub filter_drive: FloatParam,
    #[param(id = 148, name = "Filter Style", range = "linear(0, 2)", default = 0.0)]
    pub filter_style: FloatParam,
    #[param(
        id = 207,
        name = "Filter Engine",
        range = "linear(0, 2)",
        default = 0.0
    )]
    pub filter_engine: FloatParam,
    #[param(id = 149, name = "Filter Shelf", range = "linear(0, 2)", default = 0.0)]
    pub filter_shelf: FloatParam,
    #[param(id = 150, name = "Stutter On", range = "linear(0, 1)", default = 0.0)]
    pub stutter_on: FloatParam,
    #[param(
        id = 151,
        name = "Stutter Frequency",
        range = "linear(0, 7)",
        default = 3.0
    )]
    pub stutter_frequency: FloatParam,
    #[param(id = 152, name = "Stutter Sync", range = "linear(0, 3)", default = 1.0)]
    pub stutter_sync: FloatParam,
    #[param(
        id = 153,
        name = "Stutter Tempo",
        range = "linear(6, 11)",
        default = 8.0
    )]
    pub stutter_tempo: FloatParam,
    #[param(
        id = 154,
        name = "Resample Frequency",
        range = "linear(-7, 4)",
        default = 1.0
    )]
    pub stutter_resample_frequency: FloatParam,
    #[param(
        id = 155,
        name = "Stutter Resample Sync",
        range = "linear(0, 3)",
        default = 1.0
    )]
    pub stutter_resample_sync: FloatParam,
    #[param(
        id = 156,
        name = "Stutter Resample Tempo",
        range = "linear(0, 11)",
        default = 6.0
    )]
    pub stutter_resample_tempo: FloatParam,
    #[param(
        id = 157,
        name = "Stutter Softness",
        range = "linear(0, 1)",
        default = 0.2
    )]
    pub stutter_softness: FloatParam,
    #[param(id = 158, name = "Formant On", range = "linear(0, 1)", default = 0.0)]
    pub formant_on: FloatParam,
    #[param(id = 159, name = "Formant X", range = "linear(0, 1)", default = 0.5)]
    pub formant_x: FloatParam,
    #[param(id = 160, name = "Formant Y", range = "linear(0, 1)", default = 0.5)]
    pub formant_y: FloatParam,
    #[param(
        id = 161,
        name = "Distortion On",
        range = "linear(0, 1)",
        default = 0.0
    )]
    pub distortion_on: FloatParam,
    #[param(
        id = 162,
        name = "Distortion Type",
        range = "linear(0, 3)",
        default = 0.0
    )]
    pub distortion_type: FloatParam,
    #[param(
        id = 163,
        name = "Distortion Drive",
        range = "linear(-30, 30)",
        default = 0.0,
        unit = "dB"
    )]
    pub distortion_drive: FloatParam,
    #[param(
        id = 164,
        name = "Distortion Mix",
        range = "linear(0, 1)",
        default = 1.0
    )]
    pub distortion_mix: FloatParam,
    #[param(id = 165, name = "Delay On", range = "linear(0, 1)", default = 0.0)]
    pub delay_on: FloatParam,
    #[param(
        id = 166,
        name = "Delay Feedback",
        range = "linear(-1, 1)",
        default = 0.4
    )]
    pub delay_feedback: FloatParam,
    #[param(id = 167, name = "Delay Mix", range = "linear(0, 1)", default = 0.5)]
    pub delay_dry_wet: FloatParam,
    #[param(
        id = 168,
        name = "Delay Frequency",
        range = "linear(-2, 5)",
        default = 2.0
    )]
    pub delay_frequency: FloatParam,
    #[param(id = 169, name = "Delay Sync", range = "linear(0, 3)", default = 1.0)]
    pub delay_sync: FloatParam,
    #[param(id = 170, name = "Delay Tempo", range = "linear(0, 11)", default = 9.0)]
    pub delay_tempo: FloatParam,
    #[param(
        id = 217,
        name = "Delay Right Frequency",
        range = "linear(-2, 5)",
        default = 2.0
    )]
    pub delay_frequency_r: FloatParam,
    #[param(
        id = 218,
        name = "Delay Right Tempo",
        range = "linear(0, 11)",
        default = 9.0
    )]
    pub delay_tempo_r: FloatParam,
    #[param(
        id = 220,
        name = "Delay Left Steps",
        range = "linear(1, 16)",
        default = 1.0
    )]
    pub delay_steps_l: FloatParam,
    #[param(
        id = 221,
        name = "Delay Right Steps",
        range = "linear(1, 16)",
        default = 1.0
    )]
    pub delay_steps_r: FloatParam,
    #[param(
        id = 196,
        name = "Delay Spread",
        range = "linear(-1, 1)",
        default = 0.0
    )]
    pub delay_spread: FloatParam,
    #[param(id = 197, name = "Delay Damp", range = "linear(0, 1)", default = 0.0)]
    pub delay_damp: FloatParam,
    #[param(id = 198, name = "Delay Style", range = "linear(0, 1)", default = 0.0)]
    pub delay_style: FloatParam,
    #[param(id = 171, name = "Reverb On", range = "linear(0, 1)", default = 0.0)]
    pub reverb_on: FloatParam,
    #[param(
        id = 172,
        name = "Reverb Damping",
        range = "linear(0, 1)",
        default = 0.5
    )]
    pub reverb_damping: FloatParam,
    #[param(id = 173, name = "Reverb Mix", range = "linear(0, 1)", default = 0.5)]
    pub reverb_dry_wet: FloatParam,
    #[param(id = 174, name = "Reverb Time", range = "linear(0, 1)", default = 0.85)]
    pub reverb_feedback: FloatParam,
    #[param(
        id = 199,
        name = "Reverb Pre-Delay",
        range = "linear(0, 100)",
        default = 0.0,
        unit = "ms"
    )]
    pub reverb_pre_delay: FloatParam,
    #[param(id = 200, name = "Reverb Size", range = "linear(0, 1)", default = 0.5)]
    pub reverb_size: FloatParam,
    #[param(
        id = 219,
        name = "Reverb Width",
        range = "linear(0, 150)",
        default = 100.0,
        unit = "%"
    )]
    pub reverb_width: FloatParam,

    #[param(id = 201, name = "Polyphony", range = "linear(1, 32)", default = 4.0)]
    pub polyphony: FloatParam,
    #[param(
        id = 202,
        name = "Pitch Bend Range",
        range = "linear(0, 48)",
        default = 2.0
    )]
    pub pitch_bend_range: FloatParam,
    #[param(id = 203, name = "Portamento", range = "linear(-9, -1)", default = -7.0)]
    pub portamento: FloatParam,
    #[param(
        id = 204,
        name = "Portamento Type",
        range = "linear(0, 2)",
        default = 0.0
    )]
    pub portamento_type: FloatParam,
    #[param(id = 205, name = "Legato", range = "linear(0, 1)", default = 0.0)]
    pub legato: FloatParam,

    #[param(
        id = 175,
        name = "Osc 1 Uni Spread",
        range = "linear(0, 1)",
        default = 0.0
    )]
    pub osc_1_unison_spread: FloatParam,
    #[param(
        id = 176,
        name = "Osc 2 Uni Spread",
        range = "linear(0, 1)",
        default = 0.0
    )]
    pub osc_2_unison_spread: FloatParam,
    #[param(
        id = 177,
        name = "Velocity Track",
        range = "linear(-1, 1)",
        default = 0.0
    )]
    pub velocity_track: FloatParam,
    // Opt-in CHUNKED: AURA 0.17 defaults off. PARAM_VALUE on Arp On still splits
    // process so the edge lands at event time. PARAM_MOD never splits.
    #[param(
        id = 178,
        name = "Arp On",
        range = "linear(0, 1)",
        default = 0.0,
        chunk = true
    )]
    pub arp_on: FloatParam,
    #[param(
        id = 179,
        name = "Arp Frequency",
        range = "linear(-1, 4)",
        default = 2.0
    )]
    pub arp_frequency: FloatParam,
    #[param(id = 180, name = "Arp Sync", range = "linear(0, 3)", default = 1.0)]
    pub arp_sync: FloatParam,
    #[param(id = 181, name = "Arp Tempo", range = "linear(0, 11)", default = 9.0)]
    pub arp_tempo: FloatParam,
    #[param(id = 182, name = "Arp Gate", range = "linear(0, 1)", default = 0.5)]
    pub arp_gate: FloatParam,
    #[param(id = 183, name = "Arp Octaves", range = "linear(1, 4)", default = 1.0)]
    pub arp_octaves: FloatParam,
    #[param(id = 184, name = "Arp Pattern", range = "linear(0, 4)", default = 0.0)]
    pub arp_pattern: FloatParam,
    #[param(id = 192, name = "Arp Latch", range = "linear(0, 1)", default = 0.0)]
    pub arp_latch: FloatParam,

    // Helm sub oscillator phase asymmetry (FixedPointOscillator kShuffle).
    // Product maps 0..1 → pulse-width asymmetry on Square/Pulse until a full
    // phase-distortion path exists for all sub waves.
    #[param(id = 185, name = "Sub Shuffle", range = "linear(0, 1)", default = 0.0)]
    pub sub_shuffle: FloatParam,
    // Pre-filter drive soft-clip arm (Helm soft_clip_tanh into SVF/shelf). Not a filter type / not SEM topology.
    #[param(
        id = 186,
        name = "Filter Soft Clip",
        range = "linear(0, 1)",
        default = 0.0
    )]
    pub filter_tanh: FloatParam,

    #[param(
        id = 190,
        name = "Noise Color",
        range = "linear(0, 2)",
        default = 0,
        flags = "automatable"
    )]
    pub noise_color: IntParam,

    #[param(
        id = 187,
        name = "Osc 1 Supersaw Mix",
        range = "linear(0, 1)",
        default = 0.5
    )]
    pub osc_1_supersaw_mix: FloatParam,
    #[param(
        id = 188,
        name = "Osc 2 Supersaw Mix",
        range = "linear(0, 1)",
        default = 0.5
    )]
    pub osc_2_supersaw_mix: FloatParam,

    #[param(
        id = 208,
        name = "Amp Attack Shape",
        range = "linear(-1, 1)",
        default = 0.0
    )]
    pub amp_attack_shape: FloatParam,
    #[param(
        id = 209,
        name = "Amp Decay Shape",
        range = "linear(-1, 1)",
        default = 0.0
    )]
    pub amp_decay_shape: FloatParam,
    #[param(
        id = 210,
        name = "Amp Release Shape",
        range = "linear(-1, 1)",
        default = 0.0
    )]
    pub amp_release_shape: FloatParam,
    #[param(
        id = 211,
        name = "Fil Attack Shape",
        range = "linear(-1, 1)",
        default = 0.0
    )]
    pub fil_attack_shape: FloatParam,
    #[param(
        id = 212,
        name = "Fil Decay Shape",
        range = "linear(-1, 1)",
        default = 0.0
    )]
    pub fil_decay_shape: FloatParam,
    #[param(
        id = 213,
        name = "Fil Release Shape",
        range = "linear(-1, 1)",
        default = 0.0
    )]
    pub fil_release_shape: FloatParam,
    #[param(
        id = 214,
        name = "Mod Attack Shape",
        range = "linear(-1, 1)",
        default = 0.0
    )]
    pub mod_attack_shape: FloatParam,
    #[param(
        id = 215,
        name = "Mod Decay Shape",
        range = "linear(-1, 1)",
        default = 0.0
    )]
    pub mod_decay_shape: FloatParam,
    #[param(
        id = 216,
        name = "Mod Release Shape",
        range = "linear(-1, 1)",
        default = 0.0
    )]
    pub mod_release_shape: FloatParam,
}

pub(crate) fn publish_mod_source_display(params: &HelmiraParams, levels: &[f32; 14]) {
    for (slot, level) in params.mod_source_display.iter().zip(levels) {
        slot.store(
            if level.is_finite() {
                level.to_bits()
            } else {
                0.0_f32.to_bits()
            },
            Ordering::Relaxed,
        );
    }
}

pub(crate) fn load_mod_source_display(params: &HelmiraParams) -> [f32; 14] {
    std::array::from_fn(|index| {
        f32::from_bits(params.mod_source_display[index].load(Ordering::Relaxed))
    })
}

pub(crate) fn publish_playhead(
    params: &HelmiraParams,
    poly_lfo: f32,
    mono_lfo1: f32,
    mono_lfo2: f32,
    step_index: u32,
) {
    let store = |slot: &AtomicU32, value: f32| {
        slot.store(
            if value.is_finite() {
                value.to_bits()
            } else {
                0.0_f32.to_bits()
            },
            Ordering::Relaxed,
        );
    };
    store(&params.playhead_poly_lfo, poly_lfo);
    store(&params.playhead_mono_lfo1, mono_lfo1);
    store(&params.playhead_mono_lfo2, mono_lfo2);
    params.playhead_step.store(step_index, Ordering::Relaxed);
}

pub(crate) fn load_playhead(params: &HelmiraParams) -> (f32, f32, f32, u32) {
    (
        f32::from_bits(params.playhead_poly_lfo.load(Ordering::Relaxed)),
        f32::from_bits(params.playhead_mono_lfo1.load(Ordering::Relaxed)),
        f32::from_bits(params.playhead_mono_lfo2.load(Ordering::Relaxed)),
        params.playhead_step.load(Ordering::Relaxed),
    )
}

impl HelmiraParams {
    fn indication_code(&self, id: u32) -> u8 {
        usize::try_from(id)
            .ok()
            .and_then(|index| self.indication.0.get(index))
            .map_or(0, |slot| slot.load(Ordering::Relaxed))
    }

    fn set_indication_bit(&self, id: u32, bit: u8, enabled: bool) {
        let Ok(index) = usize::try_from(id) else {
            return;
        };
        let Some(slot) = self.indication.0.get(index) else {
            return;
        };
        if enabled {
            slot.fetch_or(bit, Ordering::Relaxed);
        } else {
            slot.fetch_and(!bit, Ordering::Relaxed);
        }
    }
}

pub struct Helmira;

impl PluginLogic for Helmira {
    type Params = HelmiraParams;
    type DspState = voice::DspState;

    fn state_context_supported() -> bool {
        true
    }

    fn save_state_with_context(params: &Self::Params, _context: StateContext) -> Vec<u8> {
        state::save(params)
    }

    fn load_state_with_context(params: &Self::Params, _context: StateContext, blob: &[u8]) -> bool {
        state::load(params, blob)
    }

    fn on_param_mapping(params: &Self::Params, param_id: u32, has_mapping: bool) {
        params.set_indication_bit(param_id, 1, has_mapping);
    }

    fn on_param_automation(params: &Self::Params, param_id: u32, automation_state: u32) {
        params.set_indication_bit(param_id, 2, automation_state != 0);
    }

    fn remote_control_pages() -> Option<&'static [RemoteControlsPage]> {
        Some(&[
            RemoteControlsPage {
                page_id: 1,
                section_name: "Helmira",
                page_name: "Osc",
                param_ids: &[6, 10, 7, 11, 9, 13, 18, 19],
                is_for_preset: false,
            },
            RemoteControlsPage {
                page_id: 2,
                section_name: "Helmira",
                page_name: "Filter",
                param_ids: &[143, 144, 146, 147, 36, 145, 207, 142],
                is_for_preset: false,
            },
            RemoteControlsPage {
                page_id: 3,
                section_name: "Helmira",
                page_name: "Env",
                param_ids: &[2, 3, 4, 5, 32, 33, 34, 35],
                is_for_preset: false,
            },
            RemoteControlsPage {
                page_id: 4,
                section_name: "Helmira",
                page_name: "Mod",
                param_ids: &[37, 38, 42, 43, 48, 49, 102, 193],
                is_for_preset: false,
            },
            RemoteControlsPage {
                page_id: 5,
                section_name: "Helmira",
                page_name: "FX",
                param_ids: &[163, 164, 166, 167, 173, 174, 199, 206],
                is_for_preset: false,
            },
        ])
    }

    fn info() -> PluginInfo {
        let mut info = PluginInfo::new(
            "Helmira",
            "LX Audiolabs",
            env!("CARGO_PKG_VERSION"),
            "helmira",
        );
        info.clap_id = "com.lx-audiolabs.helmira";
        info.url = "https://lx-audiolabs.dev";
        info.category = PluginCategory::Instrument;
        info.accepts_midi_in = true;
        info.midi_input_dialect = aura::MidiDialect::Clap;
        info.voice_count = 32;
        info.voice_capacity = 32;
        info.supports_tuning = true;
        info
    }

    fn tail_length(state: &Self::DspState) -> u32 {
        if state.delay_on_cached || state.reverb_on_cached {
            u32::MAX
        } else {
            0
        }
    }

    fn note_names() -> &'static [NoteNameEntry] {
        static NAMES: std::sync::OnceLock<Vec<NoteNameEntry>> = std::sync::OnceLock::new();
        NAMES.get_or_init(|| {
            const NOTES: [&str; 12] = [
                "C", "C#", "D", "D#", "E", "F", "F#", "G", "G#", "A", "A#", "B",
            ];
            (0..128)
                .map(|key| {
                    let octave = i32::try_from(key / 12).unwrap_or_default() - 1;
                    let name = Box::leak(format!("{}{octave}", NOTES[key % 12]).into_boxed_str());
                    NoteNameEntry {
                        port: 0,
                        channel: -1,
                        key: i16::try_from(key).unwrap_or_default(),
                        name,
                    }
                })
                .collect()
        })
    }

    fn factory_presets() -> &'static [FactoryPreset] {
        static PRESETS: std::sync::OnceLock<[FactoryPreset; 1]> = std::sync::OnceLock::new();
        PRESETS
            .get_or_init(|| {
                let load = |text: &str| {
                    let params = HelmiraParams::default();
                    let preset = preset::parse_native(text.as_bytes(), &params)
                        .expect("valid bundled preset");
                    params.legacy_modulation.store(false, Ordering::Relaxed);
                    params.restore_values(&preset.values.into_iter().collect::<Vec<_>>());
                    Box::leak(state::save(&params).into_boxed_slice()) as &'static [u8]
                };
                [FactoryPreset {
                    key: "init",
                    name: "Init",
                    state: FactoryPresetState::Blob(load(include_str!(
                        "../presets/factory/Init.helmira"
                    ))),
                }]
            })
            .as_slice()
    }

    fn load_preset_from_file(params: &Self::Params, path: &std::path::Path) -> Result<(), String> {
        let bytes = std::fs::read(path).map_err(|e| e.to_string())?;
        let preset = preset::parse_native(&bytes, params)?;
        params.legacy_modulation.store(false, Ordering::Relaxed);
        params.restore_values(&preset.values.into_iter().collect::<Vec<_>>());
        params.snap_smoothers();
        Ok(())
    }

    fn bus_layouts() -> Vec<BusLayout> {
        vec![BusLayout::output_only(ChannelConfig::Stereo)]
    }

    fn init(params: &Self::Params, sample_rate: f64) -> Self::DspState {
        params.set_sample_rate(sample_rate);
        params.snap_smoothers();
        voice::DspState::new_with_params(sample_rate, params)
    }

    fn reset(state: &mut Self::DspState, params: &Self::Params, config: &AudioConfig) {
        state.reset_with_params(config.sample_rate, params);
    }

    fn tuning_changed(state: &mut Self::DspState, _params: &Self::Params) {
        state.tuning_gen = state.tuning_gen.wrapping_add(1);
    }

    fn process(
        state: &mut Self::DspState,
        params: &Self::Params,
        buffer: &mut AudioBuffer<'_, f32>,
        context: &mut ProcessContext,
    ) -> ProcessStatus {
        voice::process(state, params, buffer, context)
    }

    fn editor(params: Arc<Self::Params>) -> Option<Box<dyn Editor>> {
        editor::create_editor(params)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use aura::Tuning;
    use aura::core::tuning::TuningProvider;

    #[test]
    fn mod_source_display_roundtrips_bits() {
        let params = HelmiraParams::default();
        let mut levels = [0.0_f32; 14];
        levels[3] = 0.5;
        levels[12] = -0.25;
        publish_mod_source_display(&params, &levels);
        let got = load_mod_source_display(&params);
        assert_eq!(got[3].to_bits(), 0.5_f32.to_bits());
        assert_eq!(got[12].to_bits(), (-0.25_f32).to_bits());
    }

    #[test]
    fn reset_clears_published_mod_source_levels() {
        let params = HelmiraParams::default();
        let levels = [0.5_f32; 14];
        publish_mod_source_display(&params, &levels);
        let mut state = voice::DspState::new_with_params(48_000.0, &params);
        state.reset_with_params(48_000.0, &params);
        assert_eq!(load_mod_source_display(&params), [0.0; 14]);
    }

    #[test]
    fn process_publishes_newest_voice_and_mono_mod_sources() {
        let params = HelmiraParams::default();
        instant_amp(&params);
        params.set_plain(37, 1.0); // poly LFO amp
        params.set_plain(38, 8.0); // poly LFO Hz — moves within a block
        params.set_plain(40, 0.0); // free-run
        let mut state = Helmira::init(&params, 48_000.0);
        state.mod_wheel = 0.37;
        let mut notes = NoteBuffer::new();
        notes.push(NoteEvent::on(0, 1, 60, 1.0));
        let _ = render_block(&mut state, &params, notes, 2048, 48_000.0);
        let levels = load_mod_source_display(&params);
        assert!(
            levels[3].abs() > 1e-4,
            "poly LFO display source stayed near 0: {}",
            levels[3]
        );
        assert!(
            (levels[12] - 0.37).abs() < 1e-4,
            "mod wheel display source mismatch: {}",
            levels[12]
        );
        assert!(
            levels[0] > 0.5,
            "amp env display source should be high with instant amp: {}",
            levels[0]
        );
    }

    #[test]
    fn performance_params_match_helm_ranges() {
        let params = HelmiraParams::default();
        let infos = params.param_infos();
        let info = |id: u32| {
            *infos
                .iter()
                .find(|info| info.id == id)
                .unwrap_or_else(|| panic!("missing param id {id}"))
        };
        for (id, name, min, max, default) in [
            (201, "Polyphony", 1.0, 32.0, 4.0),
            (202, "Pitch Bend Range", 0.0, 48.0, 2.0),
            (203, "Portamento", -9.0, -1.0, -7.0),
            (204, "Portamento Type", 0.0, 2.0, 0.0),
            (205, "Legato", 0.0, 1.0, 0.0),
        ] {
            assert_eq!(info(id).name, name);
            assert_eq!(info(id).range.min(), min);
            assert_eq!(info(id).range.max(), max);
            assert_eq!(params.get_plain(id), Some(default));
        }
    }

    #[test]
    fn per_note_modulatable_flags_on_core_targets() {
        const PER_NOTE: &[u32] = &[1, 6, 7, 10, 11, 36, 37, 38, 143, 144, 146, 147];
        let params = HelmiraParams::default();
        for info in params.param_infos() {
            let want = PER_NOTE.contains(&info.id);
            assert_eq!(
                info.flags.contains(ParamFlags::MODULATABLE_PER_NOTE),
                want,
                "id {} per-note flag mismatch",
                info.id
            );
        }
    }

    #[test]
    fn param_indication_mapping_bit_sets_and_clears() {
        let params = HelmiraParams::default();
        Helmira::on_param_mapping(&params, 143, true);
        assert_eq!(params.indication_code(143) & 1, 1);
        Helmira::on_param_mapping(&params, 143, false);
        assert_eq!(params.indication_code(143) & 1, 0);
    }

    #[test]
    fn param_indication_automation_nonzero_sets_bit() {
        let params = HelmiraParams::default();
        Helmira::on_param_automation(&params, 1, 2);
        assert_ne!(params.indication_code(1) & 2, 0);
        Helmira::on_param_automation(&params, 1, 0);
        assert_eq!(params.indication_code(1) & 2, 0);
    }

    #[test]
    fn param_indication_ignores_out_of_range_id() {
        let params = HelmiraParams::default();
        Helmira::on_param_mapping(&params, 9999, true);
        assert_eq!(params.indication_code(9999), 0);
    }

    #[test]
    fn plugin_info_supports_tuning() {
        assert!(Helmira::info().supports_tuning);
    }

    #[test]
    fn remote_control_pages_are_curated_and_stable() {
        let pages = Helmira::remote_control_pages().expect("custom remote pages");
        assert_eq!(pages.len(), 5);
        let expected = [
            (
                1,
                "Helmira",
                "Osc",
                [6, 10, 7, 11, 9, 13, 18, 19].as_slice(),
            ),
            (
                2,
                "Helmira",
                "Filter",
                &[143, 144, 146, 147, 36, 145, 207, 142],
            ),
            (3, "Helmira", "Env", &[2, 3, 4, 5, 32, 33, 34, 35]),
            (4, "Helmira", "Mod", &[37, 38, 42, 43, 48, 49, 102, 193]),
            (
                5,
                "Helmira",
                "FX",
                &[163, 164, 166, 167, 173, 174, 199, 206],
            ),
        ];
        let infos = HelmiraParams::default().param_infos();
        for (page, (id, section, name, params)) in pages.iter().zip(expected) {
            assert_eq!(page.page_id, id);
            assert_eq!(page.section_name, section);
            assert_eq!(page.page_name, name);
            assert_eq!(page.param_ids, params);
            assert!(!page.is_for_preset);
            assert!(page.param_ids.len() <= 8);
            for param_id in page.param_ids {
                assert!(
                    infos.iter().any(|info| info.id == *param_id),
                    "remote page {name} unknown id {param_id}"
                );
            }
        }
    }

    #[test]
    fn basic_saw_factory_preset_sets_playable_values() {
        let params = HelmiraParams::default();
        let preset = preset::parse_native(
            include_bytes!("../presets/Starter Pack/Basic Saw.helmira"),
            &params,
        )
        .expect("Basic Saw pack preset");
        params.restore_values(&preset.values.into_iter().collect::<Vec<_>>());
        assert!(!params.legacy_modulation.load(Ordering::Relaxed));
        assert_eq!(params.get_plain(9), Some(4.0));
        assert_eq!(params.get_plain(6), Some(0.7));
        assert_eq!(params.get_plain(142), Some(1.0));
        assert_eq!(params.get_plain(143), Some(90.0));
        assert_eq!(params.get_plain(2), Some(0.01));
        assert_eq!(params.get_plain(5), Some(0.2));
        // Baked former v1 legacy defaults (amp decay still 1.5, not new 2.25).
        assert_eq!(params.get_plain(3), Some(1.5));
    }

    #[test]
    fn factory_presets_embed_only_init() {
        let keys: Vec<_> = Helmira::factory_presets()
            .iter()
            .map(|preset| preset.key)
            .collect();
        assert_eq!(keys, ["init"]);
    }

    #[test]
    fn new_factory_presets_are_audible_and_differ_from_init() {
        let render = |bytes: &[u8]| {
            let params = HelmiraParams::default();
            let preset = preset::parse_native(bytes, &params).expect("pack preset");
            params.restore_values(&preset.values.into_iter().collect::<Vec<_>>());
            let mut state = Helmira::init(&params, 48_000.0);
            let mut notes = NoteBuffer::new();
            notes.push(NoteEvent::on(0, 1, 60, 1.0));
            render_block(&mut state, &params, notes, 8192, 48_000.0).0
        };
        let init = render(preset_browser::INIT);
        for (key, bytes) in [
            (
                "warm-pad",
                include_bytes!("../presets/Starter Pack/Warm Pad.helmira").as_slice(),
            ),
            (
                "mono-bass",
                include_bytes!("../presets/Starter Pack/Mono Bass.helmira").as_slice(),
            ),
            (
                "pluck",
                include_bytes!("../presets/Starter Pack/Pluck.helmira").as_slice(),
            ),
            (
                "noise-hit",
                include_bytes!("../presets/Starter Pack/Noise Hit.helmira").as_slice(),
            ),
        ] {
            let samples = render(bytes);
            assert!(signal_energy(&samples) > 1e-4, "{key} is silent");
            assert!(
                samples
                    .iter()
                    .zip(&init)
                    .any(|(sample, init)| (sample - init).abs() > 1e-5),
                "{key} matches Init"
            );
        }
    }

    #[test]
    fn output_scope_and_stereo_peaks_receive_rendered_audio() {
        use std::sync::atomic::Ordering;

        let params = HelmiraParams::default();
        instant_amp(&params);
        let mut state = Helmira::init(&params, 48_000.0);
        let mut notes = NoteBuffer::new();
        notes.push(NoteEvent::on(0, 1, 69, 1.0));
        let (left, right, _) = render_block(&mut state, &params, notes, 512, 48_000.0);
        assert!(left.iter().chain(&right).any(|sample| sample.abs() > 0.001));
        let peak_l = left.iter().map(|sample| sample.abs()).fold(0.0, f32::max);
        let peak_r = right.iter().map(|sample| sample.abs()).fold(0.0, f32::max);
        assert_eq!(
            f32::from_bits(params.output_peak_l.load(Ordering::Relaxed)).to_bits(),
            peak_l.to_bits()
        );
        assert_eq!(
            f32::from_bits(params.output_peak_r.load(Ordering::Relaxed)).to_bits(),
            peak_r.to_bits()
        );
        let tapped = params.output_tap.drain();
        assert_eq!(tapped.len(), 32);
        for (sample, index) in tapped.iter().zip((0..512).step_by(16)) {
            assert_eq!(
                sample.to_bits(),
                ((left[index] + right[index]) * 0.5).to_bits()
            );
        }
    }

    #[test]
    fn init_factory_preset_restores_dirty_master() {
        let params = HelmiraParams::default();
        params.set_plain(1, 0.37);
        params.legacy_modulation.store(true, Ordering::Relaxed);
        assert_eq!(params.get_plain(1), Some(0.37));
        let preset = Helmira::factory_presets()
            .iter()
            .find(|preset| preset.key == "init")
            .expect("Init preset");
        assert!(Helmira::apply_factory_preset(&params, preset));
        assert_eq!(params.get_plain(1), Some(0.8));
        assert!(!params.legacy_modulation.load(Ordering::Relaxed));
        assert_eq!(params.get_plain(2), Some(0.011999957025));
    }

    #[test]
    fn encode_decode_roundtrip_master() {
        let source = HelmiraParams::default();
        source.set_plain(1, 0.37);
        let blob = encode_state(&source);
        let destination = HelmiraParams::default();
        assert!(decode_state(&destination, &blob));
        assert_eq!(destination.get_plain(1), Some(0.37));
    }

    #[test]
    fn legacy_host_state_migration_preserves_routed_audio() {
        let source = HelmiraParams::default();
        source.restore_values(&preset::legacy_defaults());
        source.legacy_modulation.store(true, Ordering::Relaxed);
        for (id, plain) in [
            (6, 0.8),
            (10, 0.0),
            (40, 0.0),
            (54, 4.0),
            (55, 45.0),
            (56, 0.5),
            (57, 4.0),
            (58, 18.0),
            (59, 0.1),
        ] {
            source.set_plain(id, plain);
        }
        let restored = HelmiraParams::default();
        assert!(state::load(&restored, &encode_state(&source)));
        let render = |params: &HelmiraParams| {
            let mut dsp = Helmira::init(params, 48_000.0);
            let mut notes = NoteBuffer::new();
            notes.push(NoteEvent::on(0, 1, 69, 1.0));
            let (left, right, _) = render_block(&mut dsp, params, notes, 2048, 48_000.0);
            (left, right)
        };
        assert_eq!(render(&source), render(&restored));
        assert!(restored.legacy_modulation.load(Ordering::Relaxed));
        let reloaded = HelmiraParams::default();
        assert!(state::load(&reloaded, &state::save(&restored)));
        assert_eq!(render(&source), render(&reloaded));
    }

    #[test]
    fn reverb_time_range_widens_without_reusing_id() {
        let params = HelmiraParams::default();
        assert_eq!(params.get_plain(174), Some(0.85));
        let info = params
            .param_infos()
            .into_iter()
            .find(|info| info.id == 174)
            .unwrap();
        assert_eq!((info.range.min(), info.range.max()), (0.0, 1.0));
    }

    #[test]
    fn reverb_time_old_plain_value_decodes_after_range_widening() {
        let source = HelmiraParams::default();
        source.set_plain(174, 0.9);
        let blob = encode_state(&source);
        let destination = HelmiraParams::default();
        assert!(decode_state(&destination, &blob));
        assert_eq!(destination.get_plain(174), Some(0.9));
    }

    #[test]
    fn tail_length_zero_when_fx_off() {
        let params = HelmiraParams::default();
        let mut state = Helmira::init(&params, 48_000.0);
        let _ = render_block(&mut state, &params, NoteBuffer::new(), 1, 48_000.0);
        assert_eq!(Helmira::tail_length(&state), 0);
    }

    #[test]
    fn tail_length_max_when_reverb_cached_on() {
        let params = HelmiraParams::default();
        params.set_plain(171, 1.0);
        let mut state = Helmira::init(&params, 48_000.0);
        let _ = render_block(&mut state, &params, NoteBuffer::new(), 1, 48_000.0);
        assert_eq!(Helmira::tail_length(&state), u32::MAX);
    }

    fn render_param_mod(param_id: u32, amount: f64) -> Vec<f32> {
        let params = HelmiraParams::default();
        instant_amp(&params);
        params.set_plain(6, if param_id == 10 { 0.0 } else { 1.0 });
        params.set_plain(9, 4.0);
        params.set_plain(10, if param_id == 10 { 0.5 } else { 0.0 });
        params.set_plain(17, 0.0);
        params.set_plain(142, 1.0);
        params.set_plain(143, 72.0);
        params.set_plain(144, 0.2);
        if param_id == 36 {
            params.set_plain(32, 0.0);
            params.set_plain(33, 4.0);
            params.set_plain(34, 0.0);
        }
        let mut state = Helmira::init(&params, 48_000.0);
        let mut notes = NoteBuffer::new();
        notes.push(NoteEvent::on(0, 7, 60, 1.0));
        notes.push(NoteEvent {
            sample_offset: 1,
            note_id: 7,
            port_index: 0,
            channel: 0,
            key: 60,
            kind: NoteEventKind::ParamMod { param_id, amount },
        });
        render_block(&mut state, &params, notes, 512, 48_000.0).0
    }

    fn render_sh_res_param_mod(amount: f64) -> Vec<f32> {
        let params = HelmiraParams::default();
        instant_amp(&params);
        params.set_plain(6, 1.0);
        params.set_plain(9, 4.0);
        params.set_plain(10, 0.0);
        params.set_plain(17, 0.0);
        params.set_plain(142, 1.0);
        params.set_plain(143, 72.0);
        params.set_plain(144, 0.5);
        params.set_plain(148, 2.0); // SH
        params.set_plain(149, 2.0); // high shelf
        let mut state = Helmira::init(&params, 48_000.0);
        let mut notes = NoteBuffer::new();
        notes.push(NoteEvent::on(0, 7, 60, 1.0));
        notes.push(NoteEvent {
            sample_offset: 1,
            note_id: 7,
            port_index: 0,
            channel: 0,
            key: 60,
            kind: NoteEventKind::ParamMod {
                param_id: 144,
                amount,
            },
        });
        render_block(&mut state, &params, notes, 512, 48_000.0).0
    }

    #[test]
    fn param_mod_filter_blend_changes_timbre_per_note() {
        let lowpass = render_param_mod(146, 0.0);
        let highpass = render_param_mod(146, 2.0);
        assert!(
            lowpass
                .iter()
                .zip(highpass)
                .any(|(a, b)| (a - b).abs() > 1e-5)
        );
    }

    #[test]
    fn process_publishes_lfo_and_step_playheads() {
        let params = HelmiraParams::default();
        instant_amp(&params);
        params.set_plain(38, 8.0);
        params.set_plain(40, 0.0);
        params.set_plain(43, 10.0);
        params.set_plain(45, 0.0);
        params.set_plain(104, 4.0);
        params.set_plain(105, 10.0);
        params.set_plain(106, 0.0);
        params.set_plain(108, 0.0);
        let mut state = Helmira::init(&params, 48_000.0);
        let mut notes = NoteBuffer::new();
        notes.push(NoteEvent::on(0, 1, 60, 1.0));
        let _ = render_block(&mut state, &params, notes, 4_801, 48_000.0);
        let (poly, mono1, _mono2, step) = load_playhead(&params);
        assert!(poly > 0.0, "poly LFO playhead stayed at 0: {poly}");
        assert!(mono1 > 0.0, "mono LFO 1 playhead stayed at 0: {mono1}");
        assert_eq!(step, 1);
    }

    #[test]
    fn reset_clears_published_playheads() {
        let params = HelmiraParams::default();
        publish_playhead(&params, 0.4, 0.5, 0.6, 7);
        let mut state = voice::DspState::new_with_params(48_000.0, &params);
        state.reset_with_params(48_000.0, &params);
        assert_eq!(load_playhead(&params), (-1.0, 0.0, 0.0, 0));
    }

    #[test]
    fn param_mod_resonance_changes_sh_shelf_gain_per_note() {
        let lower = render_sh_res_param_mod(-0.4);
        let higher = render_sh_res_param_mod(0.4);
        assert!(lower.iter().zip(higher).any(|(a, b)| (a - b).abs() > 1e-5));
    }

    #[test]
    fn param_mod_pitch_shifts_frequency() {
        let base = render_param_mod(7, 0.0);
        let shifted = render_param_mod(7, 0.25);
        assert!(base.iter().zip(shifted).any(|(a, b)| (a - b).abs() > 1e-5));
    }

    #[test]
    fn param_mod_amp_changes_level() {
        let base = render_param_mod(1, 0.0);
        let louder = render_param_mod(1, 0.5);
        assert!(signal_energy(&base) < signal_energy(&louder));
    }

    #[test]
    fn param_mod_osc1_vol_changes_level() {
        let base = render_param_mod(6, 0.0);
        let lower = render_param_mod(6, -0.25);
        assert!(signal_energy(&lower) < signal_energy(&base));
    }

    #[test]
    fn param_mod_osc2_vol_changes_level_with_osc1_muted() {
        let base = render_param_mod(10, 0.0);
        let lower = render_param_mod(10, -0.25);
        assert!(signal_energy(&lower) < signal_energy(&base));
    }

    #[test]
    fn param_mod_fil_env_depth_changes_cutoff_motion() {
        let base = render_param_mod(36, 0.0);
        let modulated = render_param_mod(36, 48.0);
        assert!(
            base.iter()
                .zip(modulated)
                .any(|(a, b)| (a - b).abs() > 1e-5)
        );
    }

    fn render_two_note_cutoff_mods(second_amount: f64) -> Vec<f32> {
        let params = HelmiraParams::default();
        instant_amp(&params);
        params.set_plain(6, 1.0);
        params.set_plain(9, 4.0);
        params.set_plain(10, 0.0);
        params.set_plain(17, 0.0);
        params.set_plain(142, 1.0);
        params.set_plain(143, 72.0);
        let mut state = Helmira::init(&params, 48_000.0);
        let mut notes = NoteBuffer::new();
        for (note_id, key) in [(7, 60), (8, 64)] {
            notes.push(NoteEvent::on(0, note_id, key, 1.0));
        }
        for (note_id, key, amount) in [(7, 60, -0.5), (8, 64, second_amount)] {
            notes.push(NoteEvent {
                sample_offset: 1,
                note_id,
                port_index: 0,
                channel: 0,
                key,
                kind: NoteEventKind::ParamMod {
                    param_id: 143,
                    amount,
                },
            });
        }
        render_block(&mut state, &params, notes, 512, 48_000.0).0
    }

    #[test]
    fn two_notes_different_cutoff_mod_diverge() {
        let different = render_two_note_cutoff_mods(0.5);
        let same = render_two_note_cutoff_mods(-0.5);
        assert!(
            different
                .iter()
                .zip(same)
                .any(|(a, b)| (a - b).abs() > 1e-5)
        );
    }

    #[test]
    fn osc_params_match_helm_mix_defaults() {
        let params = HelmiraParams::default();
        for id in [6, 10] {
            assert_eq!(params.get_plain(id), Some(0.5477225575));
        }
        for id in [7, 8, 11, 12] {
            assert_eq!(params.get_plain(id), Some(0.0));
        }
        for id in [9, 13] {
            assert_eq!(params.get_plain(id), Some(4.0));
        }

        let infos = params.param_infos();
        let info = |id: u32| *infos.iter().find(|info| info.id == id).unwrap();
        for (id, name, min, max) in [
            (6, "Osc 1 Volume", 0.0, 1.0),
            (7, "Osc 1 Transpose", -48.0, 48.0),
            (8, "Osc 1 Tune", -1.0, 1.0),
            (9, "Osc 1 Waveform", 0.0, 12.0),
            (10, "Osc 2 Volume", 0.0, 1.0),
            (11, "Osc 2 Transpose", -48.0, 48.0),
            (12, "Osc 2 Tune", -1.0, 1.0),
            (13, "Osc 2 Waveform", 0.0, 12.0),
        ] {
            assert_eq!(info(id).name, name);
            assert_eq!(info(id).range.min(), min);
            assert_eq!(info(id).range.max(), max);
        }
        assert_eq!(info(7).unit, ParamUnit::Semitones);
        assert_eq!(info(8).unit, ParamUnit::Semitones);
        assert_eq!(info(11).unit, ParamUnit::Semitones);
        assert_eq!(info(12).unit, ParamUnit::Semitones);
    }

    #[test]
    fn sub_noise_params_match_helm_defaults() {
        let params = HelmiraParams::default();
        assert_eq!(params.get_plain(14), Some(0.0));
        assert_eq!(params.get_plain(15), Some(2.0));
        assert_eq!(params.get_plain(16), Some(0.0));
        assert_eq!(params.get_plain(17), Some(0.0));

        let infos = params.param_infos();
        let info = |id: u32| *infos.iter().find(|info| info.id == id).unwrap();
        for (id, name, min, max) in [
            (14, "Sub Volume", 0.0, 1.0),
            (15, "Sub Waveform", 0.0, 10.0),
            (16, "Sub Octave", 0.0, 1.0),
            (17, "Noise Volume", 0.0, 1.0),
        ] {
            assert_eq!(info(id).name, name);
            assert_eq!(info(id).range.min(), min);
            assert_eq!(info(id).range.max(), max);
        }
    }

    #[test]
    fn noise_color_is_a_discrete_automatable_parameter_defaulting_to_white() {
        let params = HelmiraParams::default();
        assert_eq!(params.get_plain(190), Some(0.0));
        let info = *params
            .param_infos()
            .iter()
            .find(|info| info.id == 190)
            .expect("Noise Color parameter");
        assert_eq!(info.name, "Noise Color");
        assert_eq!(info.range.min(), 0.0);
        assert_eq!(info.range.max(), 2.0);
        assert_eq!(info.kind, ParamValueKind::Int);
        assert!(info.flags.contains(ParamFlags::AUTOMATABLE));
    }

    #[test]
    fn filter_soft_clip_defaults_to_off() {
        assert_eq!(HelmiraParams::default().get_plain(186), Some(0.0));
    }

    #[test]
    fn pink_and_brown_noise_render_differently_from_white() {
        let render = |color: f64| {
            let params = HelmiraParams::default();
            instant_amp(&params);
            params.set_plain(6, 0.0);
            params.set_plain(10, 0.0);
            params.set_plain(14, 0.0);
            params.set_plain(17, 1.0);
            params.set_plain(190, color);
            let mut state = Helmira::init(&params, 48_000.0);
            let mut notes = NoteBuffer::new();
            notes.push(NoteEvent::on(0, 1, 60, 1.0));
            render_block(&mut state, &params, notes, 512, 48_000.0).0
        };
        let white = render(0.0);
        for color in [1.0, 2.0] {
            let colored = render(color);
            assert!(colored.iter().all(|sample| sample.is_finite()));
            assert!(
                white
                    .iter()
                    .zip(&colored)
                    .any(|(white, colored)| (white - colored).abs() > 1e-6)
            );
        }
    }

    #[test]
    fn cross_mod_param_matches_helm_default() {
        let params = HelmiraParams::default();
        assert_eq!(params.get_plain(18), Some(0.0));

        let infos = params.param_infos();
        let info = *infos.iter().find(|info| info.id == 18).unwrap();
        assert_eq!(info.name, "Cross Mod");
        assert_eq!(info.range.min(), 0.0);
        assert_eq!(info.range.max(), 0.5);
    }

    #[test]
    fn feedback_params_match_helm_defaults() {
        let params = HelmiraParams::default();
        for id in [19, 20, 21] {
            assert_eq!(params.get_plain(id), Some(0.0));
        }

        let infos = params.param_infos();
        let info = |id: u32| *infos.iter().find(|info| info.id == id).unwrap();
        for (id, name, min, max) in [
            (19, "Feedback Amt", -1.0, 1.0),
            (20, "Feedback Trans", -24.0, 24.0),
            (21, "Feedback Tune", -1.0, 1.0),
        ] {
            assert_eq!(info(id).name, name);
            assert_eq!(info(id).range.min(), min);
            assert_eq!(info(id).range.max(), max);
        }
    }

    #[test]
    fn unison_params_match_helm_defaults() {
        let params = HelmiraParams::default();
        for (id, default) in [
            (22, 1.0),
            (23, 10.0),
            (24, 0.0),
            (25, 1.0),
            (26, 10.0),
            (27, 0.0),
        ] {
            assert_eq!(params.get_plain(id), Some(default));
        }

        let infos = params.param_infos();
        let info = |id: u32| *infos.iter().find(|info| info.id == id).unwrap();
        for (id, name, min, max) in [
            (22, "Osc 1 Uni Voices", 1.0, 15.0),
            (23, "Osc 1 Uni Detune", 0.0, 100.0),
            (24, "Osc 1 Harmonize", 0.0, 1.0),
            (25, "Osc 2 Uni Voices", 1.0, 15.0),
            (26, "Osc 2 Uni Detune", 0.0, 100.0),
            (27, "Osc 2 Harmonize", 0.0, 1.0),
        ] {
            assert_eq!(info(id).name, name);
            assert_eq!(info(id).range.min(), min);
            assert_eq!(info(id).range.max(), max);
        }
        assert_eq!(info(23).unit, ParamUnit::None);
        assert_eq!(info(26).unit, ParamUnit::None);
    }

    #[test]
    fn mod_fil_env_params_match_helm_defaults() {
        let params = HelmiraParams::default();
        for (id, default) in [
            (28, 0.0),
            (29, 2.25),
            (30, 0.5),
            (31, 2.25),
            (32, 0.0),
            (33, 2.25),
            (34, 0.5),
            (35, 2.25),
            (36, 0.0),
        ] {
            assert_eq!(params.get_plain(id), Some(default));
        }

        let infos = params.param_infos();
        let info = |id: u32| *infos.iter().find(|info| info.id == id).unwrap();
        for (id, name, min, max) in [
            (28, "Mod Attack", 0.0, 16.0),
            (29, "Mod Decay", 0.0, 16.0),
            (30, "Mod Sustain", 0.0, 1.0),
            (31, "Mod Release", 0.0, 16.0),
            (32, "Fil Attack", 0.0, 16.0),
            (33, "Fil Decay", 0.0, 16.0),
            (34, "Fil Sustain", 0.0, 1.0),
            (35, "Fil Release", 0.0, 16.0),
            (36, "Fil Env Depth", -128.0, 128.0),
        ] {
            assert_eq!(info(id).name, name);
            assert_eq!(info(id).range.min(), min);
            assert_eq!(info(id).range.max(), max);
        }
        for id in [28, 29, 31, 32, 33, 35] {
            assert_eq!(info(id).unit, ParamUnit::Seconds);
        }
        assert_eq!(info(36).unit, ParamUnit::Semitones);
    }

    #[test]
    fn poly_lfo_params_match_defaults() {
        let params = HelmiraParams::default();
        for (id, default) in [(37, 1.0), (38, 2.0), (39, 0.0), (40, 1.0), (41, 7.0)] {
            assert_eq!(params.get_plain(id), Some(default));
        }

        let infos = params.param_infos();
        let info = |id: u32| *infos.iter().find(|info| info.id == id).unwrap();
        for (id, name, min, max) in [
            (37, "Poly LFO Amp", -1.0, 1.0),
            (38, "Poly LFO Frequency", 0.0078125, 64.0),
            (39, "Poly LFO Waveform", 0.0, 12.0),
            (40, "Poly LFO Sync", 0.0, 3.0),
            (41, "Poly LFO Tempo", 0.0, 11.0),
        ] {
            assert_eq!(info(id).name, name);
            assert_eq!(info(id).range.min(), min);
            assert_eq!(info(id).range.max(), max);
        }
        assert_eq!(info(38).unit, ParamUnit::Hz);
    }

    #[test]
    fn mono_lfo_params_match_helm_defaults() {
        let params = HelmiraParams::default();
        for (id, default) in [
            (42, 1.0),
            (43, 2.0),
            (44, 0.0),
            (45, 1.0),
            (46, 6.0),
            (47, 2.0),
            (48, 1.0),
            (49, 2.0),
            (50, 0.0),
            (51, 1.0),
            (52, 7.0),
            (53, 2.0),
        ] {
            assert_eq!(params.get_plain(id), Some(default));
        }

        let infos = params.param_infos();
        let info = |id: u32| *infos.iter().find(|info| info.id == id).unwrap();
        for (id, name, min, max) in [
            (42, "Mono LFO 1 Amp", -1.0, 1.0),
            (43, "Mono LFO 1 Frequency", 0.0078125, 64.0),
            (44, "Mono LFO 1 Waveform", 0.0, 12.0),
            (45, "Mono LFO 1 Sync", 0.0, 3.0),
            (46, "Mono LFO 1 Tempo", 0.0, 11.0),
            (47, "Mono LFO 1 Retrigger", 0.0, 2.0),
            (48, "Mono LFO 2 Amp", -1.0, 1.0),
            (49, "Mono LFO 2 Frequency", 0.0078125, 64.0),
            (50, "Mono LFO 2 Waveform", 0.0, 12.0),
            (51, "Mono LFO 2 Sync", 0.0, 3.0),
            (52, "Mono LFO 2 Tempo", 0.0, 11.0),
            (53, "Mono LFO 2 Retrigger", 0.0, 2.0),
        ] {
            assert_eq!(info(id).name, name);
            assert_eq!(info(id).range.min(), min);
            assert_eq!(info(id).range.max(), max);
        }
        assert_eq!(info(43).unit, ParamUnit::Hz);
        assert_eq!(info(49).unit, ParamUnit::Hz);
    }

    #[test]
    fn user_route_params_default_off() {
        let params = HelmiraParams::default();
        let infos = params.param_infos();
        assert_eq!(
            infos
                .iter()
                .filter(|info| (54..=101).contains(&info.id))
                .count(),
            48
        );
        let info = |id: u32| *infos.iter().find(|info| info.id == id).unwrap();
        for slot in 0..16 {
            let src = 54 + slot * 3;
            let dst = src + 1;
            let amount = src + 2;
            assert_eq!(params.get_plain(src), Some(0.0));
            assert_eq!(params.get_plain(dst), Some(0.0));
            assert_eq!(params.get_plain(amount), Some(0.0));
            assert_eq!(info(src).range.min(), 0.0);
            assert_eq!(info(src).range.max(), 13.0);
            assert_eq!(info(dst).range.min(), 0.0);
            assert_eq!(info(dst).range.max(), 85.0);
            assert_eq!(info(amount).range.min(), -1.0);
            assert_eq!(info(amount).range.max(), 1.0);
        }
    }

    #[test]
    fn smooth_random_params_defaults() {
        let params = HelmiraParams::default();
        assert_eq!(params.get_plain(102), Some(1.0));
        assert_eq!(params.get_plain(103), Some(0.9));
        assert_eq!(params.get_plain(193), Some(1.0));
        assert_eq!(params.get_plain(194), Some(0.0));
        assert_eq!(params.get_plain(195), Some(7.0));
        let infos = params.param_infos();
        let info = |id: u32| *infos.iter().find(|info| info.id == id).unwrap();
        for (id, name, min, max) in [
            (102, "Smooth Random Amp", -1.0, 1.0),
            (103, "Smooth Random Smooth", 0.0, 0.999),
            (193, "Smooth Random Rate", 0.01, 20.0),
            (194, "Smooth Random Sync", 0.0, 3.0),
            (195, "Smooth Random Tempo", 0.0, 12.0),
        ] {
            assert_eq!(info(id).name, name);
            assert_eq!(info(id).range.min(), min);
            assert_eq!(info(id).range.max(), max);
        }
    }

    #[test]
    fn user_route_src_dst_ranges_include_new_ids() {
        let params = HelmiraParams::default();
        let infos = params.param_infos();
        let info = |id: u32| *infos.iter().find(|info| info.id == id).unwrap();
        for slot in 0..16 {
            let src = 54 + slot * 3;
            assert_eq!(info(src).range.min(), 0.0);
            assert_eq!(info(src).range.max(), 13.0);
            assert_eq!(info(src + 1).range.min(), 0.0);
            assert_eq!(info(src + 1).range.max(), 85.0);
        }
    }

    #[test]
    fn step_seq_params_match_helm_defaults() {
        let params = HelmiraParams::default();
        for (id, default) in [
            (104, 8.0),
            (105, 4.0),
            (106, 1.0),
            (107, 7.0),
            (108, 2.0),
            (109, 0.0),
            (191, 0.0),
        ] {
            assert_eq!(params.get_plain(id), Some(default));
        }
        for id in 110..=141 {
            assert_eq!(params.get_plain(id), Some(0.0));
        }

        let infos = params.param_infos();
        let info = |id: u32| *infos.iter().find(|info| info.id == id).unwrap();
        for (id, name, min, max) in [
            (104, "Num Steps", 1.0, 32.0),
            (105, "Step Rate", 0.01, 64.0),
            (106, "Step Sync", 0.0, 3.0),
            (107, "Step Tempo", 0.0, 11.0),
            (108, "Step Retrigger", 0.0, 2.0),
            (109, "Step Smooth", 0.0, 0.5),
            (191, "Step Play Mode", 0.0, 2.0),
        ] {
            assert_eq!(info(id).name, name);
            assert_eq!(info(id).range.min(), min);
            assert_eq!(info(id).range.max(), max);
        }
        assert_eq!(info(105).unit, ParamUnit::Hz);
        for id in 110..=141 {
            assert_eq!(info(id).range.min(), -1.0);
            assert_eq!(info(id).range.max(), 1.0);
        }
    }

    #[test]
    fn filter_core_params_match_helm_defaults() {
        let params = HelmiraParams::default();
        for (id, default) in [(142, 0.0), (143, 80.0), (144, 0.5), (145, 0.0), (146, 0.0)] {
            assert_eq!(params.get_plain(id), Some(default));
        }
        let infos = params.param_infos();
        let info = |id: u32| *infos.iter().find(|info| info.id == id).unwrap();
        for (id, name, min, max) in [
            (142, "Filter On", 0.0, 1.0),
            (143, "Cutoff", 28.0, 127.0),
            (144, "Resonance", 0.0, 1.0),
            (145, "Keytrack", -1.0, 1.0),
            (146, "Filter Blend", 0.0, 2.0),
        ] {
            assert_eq!(info(id).name, name);
            assert_eq!(info(id).range.min(), min);
            assert_eq!(info(id).range.max(), max);
        }
        assert_eq!(params.get_plain(36), Some(0.0));
    }

    #[test]
    fn m4_fx_params_match_helm_defaults() {
        let params = HelmiraParams::default();
        let expected = [
            (147, "Filter Drive", -12.0, 20.0, 0.0),
            (148, "Filter Style", 0.0, 2.0, 0.0),
            (149, "Filter Shelf", 0.0, 2.0, 0.0),
            (150, "Stutter On", 0.0, 1.0, 0.0),
            (151, "Stutter Frequency", 0.0, 7.0, 3.0),
            (152, "Stutter Sync", 0.0, 3.0, 1.0),
            (153, "Stutter Tempo", 6.0, 11.0, 8.0),
            (154, "Resample Frequency", -7.0, 4.0, 1.0),
            (155, "Stutter Resample Sync", 0.0, 3.0, 1.0),
            (156, "Stutter Resample Tempo", 0.0, 11.0, 6.0),
            (157, "Stutter Softness", 0.0, 1.0, 0.2),
            (158, "Formant On", 0.0, 1.0, 0.0),
            (159, "Formant X", 0.0, 1.0, 0.5),
            (160, "Formant Y", 0.0, 1.0, 0.5),
            (161, "Distortion On", 0.0, 1.0, 0.0),
            (162, "Distortion Type", 0.0, 3.0, 0.0),
            (163, "Distortion Drive", -30.0, 30.0, 0.0),
            (164, "Distortion Mix", 0.0, 1.0, 1.0),
            (165, "Delay On", 0.0, 1.0, 0.0),
            (166, "Delay Feedback", -1.0, 1.0, 0.4),
            (167, "Delay Mix", 0.0, 1.0, 0.5),
            (168, "Delay Frequency", -2.0, 5.0, 2.0),
            (169, "Delay Sync", 0.0, 3.0, 1.0),
            (170, "Delay Tempo", 0.0, 11.0, 9.0),
            (171, "Reverb On", 0.0, 1.0, 0.0),
            (172, "Reverb Damping", 0.0, 1.0, 0.5),
            (173, "Reverb Mix", 0.0, 1.0, 0.5),
            (174, "Reverb Time", 0.0, 1.0, 0.85),
        ];
        let infos = params.param_infos();
        for (id, name, min, max, default) in expected {
            assert_eq!(params.get_plain(id), Some(default), "default for {id}");
            let info = infos.iter().find(|info| info.id == id).unwrap();
            assert_eq!(info.name, name, "name for {id}");
            assert_eq!(info.range.min(), min, "min for {id}");
            assert_eq!(info.range.max(), max, "max for {id}");
        }
        assert_eq!(
            infos.iter().find(|info| info.id == 147).unwrap().unit,
            ParamUnit::Db
        );
        assert_eq!(
            infos.iter().find(|info| info.id == 163).unwrap().unit,
            ParamUnit::Db
        );
    }

    #[test]
    fn fx_pimp_params_match_defaults() {
        let params = HelmiraParams::default();
        let expected = [
            (196, "Delay Spread", -1.0, 1.0, 0.0),
            (197, "Delay Damp", 0.0, 1.0, 0.0),
            (198, "Delay Style", 0.0, 1.0, 0.0),
            (199, "Reverb Pre-Delay", 0.0, 100.0, 0.0),
            (200, "Reverb Size", 0.0, 1.0, 0.5),
        ];
        let infos = params.param_infos();
        for (id, name, min, max, default) in expected {
            assert_eq!(params.get_plain(id), Some(default), "default for {id}");
            let info = infos.iter().find(|info| info.id == id).unwrap();
            assert_eq!(info.name, name, "name for {id}");
            assert_eq!(info.range.min(), min, "min for {id}");
            assert_eq!(info.range.max(), max, "max for {id}");
        }
        assert_eq!(
            infos.iter().find(|info| info.id == 199).unwrap().unit,
            ParamUnit::Milliseconds
        );
    }

    #[test]
    fn m45_dsp_leftover_params_match_defaults() {
        let params = HelmiraParams::default();
        let expected = [
            (175, "Osc 1 Uni Spread", 0.0, 1.0, 0.0),
            (176, "Osc 2 Uni Spread", 0.0, 1.0, 0.0),
            (177, "Velocity Track", -1.0, 1.0, 0.0),
            (178, "Arp On", 0.0, 1.0, 0.0),
            (179, "Arp Frequency", -1.0, 4.0, 2.0),
            (180, "Arp Sync", 0.0, 3.0, 1.0),
            (181, "Arp Tempo", 0.0, 11.0, 9.0),
            (182, "Arp Gate", 0.0, 1.0, 0.5),
            (183, "Arp Octaves", 1.0, 4.0, 1.0),
            (184, "Arp Pattern", 0.0, 4.0, 0.0),
            (192, "Arp Latch", 0.0, 1.0, 0.0),
            (185, "Sub Shuffle", 0.0, 1.0, 0.0),
        ];
        let infos = params.param_infos();
        for (id, name, min, max, default) in expected {
            assert_eq!(params.get_plain(id), Some(default), "default for {id}");
            let info = infos.iter().find(|info| info.id == id).unwrap();
            assert_eq!(info.name, name, "name for {id}");
            assert_eq!(info.range.min(), min, "min for {id}");
            assert_eq!(info.range.max(), max, "max for {id}");
        }
    }

    fn render_velocity_case(velocity: f64, track: f64, route: bool) -> Vec<f32> {
        let params = HelmiraParams::default();
        instant_amp(&params);
        params.set_plain(6, 1.0);
        params.set_plain(9, 4.0);
        params.set_plain(10, 0.0);
        params.set_plain(14, 0.0);
        params.set_plain(17, 0.0);
        params.set_plain(177, track);
        if route {
            params.set_plain(54, 9.0);
            params.set_plain(55, 1.0);
            params.set_plain(56, 1.0);
        }
        let mut state = Helmira::init(&params, 48_000.0);
        let mut notes = NoteBuffer::new();
        notes.push(NoteEvent::on(0, 1, 69, velocity));
        render_block(&mut state, &params, notes, 1024, 48_000.0).0
    }

    fn signal_energy(samples: &[f32]) -> f32 {
        samples.iter().map(|sample| sample * sample).sum()
    }

    #[test]
    fn velocity_track_zero_matches_full_velocity_independent_level() {
        let quiet = render_velocity_case(0.2, 0.0, false);
        let full = render_velocity_case(1.0, 0.0, false);
        assert!((signal_energy(&quiet) - signal_energy(&full)).abs() < 1e-6);
    }

    #[test]
    fn velocity_track_one_scales_with_note_velocity() {
        let quiet = render_velocity_case(0.25, 1.0, false);
        let full = render_velocity_case(1.0, 1.0, false);
        assert!(signal_energy(&quiet) < signal_energy(&full) * 0.1);
    }

    #[test]
    fn velocity_as_route_source_changes_level() {
        let quiet = render_velocity_case(0.0, 0.0, true);
        let full = render_velocity_case(1.0, 0.0, true);
        assert!((signal_energy(&quiet) - signal_energy(&full)).abs() > 1e-4);
    }

    fn render_unison_spread(spread: f64) -> (Vec<f32>, Vec<f32>) {
        let params = HelmiraParams::default();
        instant_amp(&params);
        params.set_plain(6, 1.0);
        params.set_plain(9, 4.0);
        params.set_plain(10, 0.0);
        params.set_plain(14, 0.0);
        params.set_plain(17, 0.0);
        params.set_plain(22, 5.0);
        params.set_plain(23, 12.0);
        params.set_plain(175, spread);
        let mut state = Helmira::init(&params, 48_000.0);
        let mut notes = NoteBuffer::new();
        notes.push(NoteEvent::on(0, 1, 69, 1.0));
        let (left, right, _) = render_block(&mut state, &params, notes, 2048, 48_000.0);
        (left, right)
    }

    #[test]
    fn unison_phase_changes_new_notes_but_never_rephases_a_held_note() {
        let render = |amount: f64, voices: f64| {
            let params = HelmiraParams::default();
            instant_amp(&params);
            params.set_plain(22, voices);
            params.set_plain(25, voices);
            params.set_plain(222, amount);
            let mut state = Helmira::init(&params, 48_000.0);
            let mut notes = NoteBuffer::new();
            notes.push(NoteEvent::on(17, 1, 60, 1.0));
            let first = render_block(&mut state, &params, notes, 512, 48_000.0).0;
            params.set_plain(222, 1.0 - amount);
            params.set_plain(223, 1.0);
            let held = render_block(&mut state, &params, NoteBuffer::new(), 512, 48_000.0).0;
            (first, held)
        };
        let single_reset = render(0.0, 1.0);
        let single_phase = render(1.0, 1.0);
        assert_eq!(single_reset, single_phase);
        let reset = render(0.0, 7.0);
        let phased = render(1.0, 7.0);
        assert_ne!(reset.0, phased.0);
        assert!(reset.0[..17].iter().all(|sample| *sample == 0.0));
        assert!(phased.0.iter().chain(&phased.1).all(|s| s.is_finite()));

        // Changing the controls while held must match an untouched rendering.
        let params = HelmiraParams::default();
        instant_amp(&params);
        params.set_plain(22, 7.0);
        params.set_plain(25, 7.0);
        let mut state = Helmira::init(&params, 48_000.0);
        let mut notes = NoteBuffer::new();
        notes.push(NoteEvent::on(17, 1, 60, 1.0));
        render_block(&mut state, &params, notes, 512, 48_000.0);
        let untouched = render_block(&mut state, &params, NoteBuffer::new(), 512, 48_000.0).0;
        assert_eq!(reset.1, untouched);
    }

    fn stereo_width(left: &[f32], right: &[f32]) -> f32 {
        left.iter()
            .zip(right)
            .map(|(left, right)| (left - right).abs())
            .sum()
    }

    #[test]
    fn output_width_ramps_instead_of_jumping() {
        let params = HelmiraParams::default();
        instant_amp(&params);
        params.set_plain(6, 1.0);
        params.set_plain(9, 4.0);
        params.set_plain(10, 0.0);
        params.set_plain(14, 0.0);
        params.set_plain(17, 0.0);
        params.set_plain(22, 3.0);
        params.set_plain(23, 20.0);
        params.set_plain(175, 1.0);
        params.set_plain(206, 0.0);
        let mut state = Helmira::init(&params, 48_000.0);
        let mut notes = NoteBuffer::new();
        notes.push(NoteEvent::on(0, 1, 60, 1.0));
        let _ = render_block(&mut state, &params, notes, 512, 48_000.0);
        // No snap: host-like automation should ramp, not zipper.
        params.set_plain(206, 150.0);
        assert!(params.width.is_smoothing());
        let (left, right, _) = render_block(&mut state, &params, NoteBuffer::new(), 64, 48_000.0);
        let early = stereo_width(&left[..8], &right[..8]);
        let late = stereo_width(&left[56..], &right[56..]);
        assert!(
            late > early,
            "width smoother must open the image over samples"
        );
    }

    #[test]
    fn output_width_scales_side_signal() {
        let render = |width: f64| {
            let params = HelmiraParams::default();
            instant_amp(&params);
            params.set_plain(6, 1.0);
            params.set_plain(10, 0.0);
            params.set_plain(22, 5.0);
            params.set_plain(23, 12.0);
            params.set_plain(175, 1.0);
            assert_eq!(params.get_plain(206), Some(100.0));
            params.set_plain(206, width);
            let mut state = Helmira::init(&params, 48_000.0);
            // init snaps smoothers so steady-state side ratio is exact.
            let mut notes = NoteBuffer::new();
            notes.push(NoteEvent::on(0, 1, 60, 1.0));
            let (left, right, _) = render_block(&mut state, &params, notes, 2048, 48_000.0);
            (left, right)
        };
        let (l0, r0) = render(0.0);
        let (l1, r1) = render(100.0);
        let (l2, r2) = render(150.0);
        let side1 = stereo_width(&l1, &r1);
        let side2 = stereo_width(&l2, &r2);
        assert!(stereo_width(&l0, &r0) < 1e-5);
        assert!(side1 > 1e-3);
        assert!((side2 / side1 - 1.5).abs() < 1e-4);
    }

    #[test]
    fn output_width_then_floor_keeps_bass_mono_while_highs_stay_wide() {
        // Bus order lock: voices/FX sum → Width (mid/side) → Mono Floor → Master → out.
        // Width 150% + floor 180 Hz: bass side energy collapses; highs keep width boost.
        let render = |floor_hz: f64| {
            let params = HelmiraParams::default();
            instant_amp(&params);
            params.set_plain(6, 1.0);
            params.set_plain(10, 0.0);
            params.set_plain(14, 0.0);
            params.set_plain(17, 0.0);
            params.set_plain(22, 5.0);
            params.set_plain(23, 30.0);
            params.set_plain(175, 1.0);
            params.set_plain(206, 150.0);
            params.set_plain(189, floor_hz);
            let mut state = Helmira::init(&params, 48_000.0);
            let mut notes = NoteBuffer::new();
            notes.push(NoteEvent::on(0, 1, 36, 1.0)); // low fundamental
            let bass = render_block(&mut state, &params, notes, 8192, 48_000.0);
            let mut notes = NoteBuffer::new();
            notes.push(NoteEvent::on(0, 2, 96, 1.0)); // high fundamental
            let mut state = Helmira::init(&params, 48_000.0);
            let high = render_block(&mut state, &params, notes, 8192, 48_000.0);
            (
                stereo_width(&bass.0, &bass.1),
                stereo_width(&high.0, &high.1),
            )
        };
        let (bass_open, high_open) = render(0.0);
        let (bass_floor, high_floor) = render(180.0);
        assert!(bass_open > 1e-3 && high_open > 1e-3);
        // Floor after width: bass side collapses more than highs (same width gain on both).
        let bass_ratio = bass_floor / bass_open;
        let high_ratio = high_floor / high_open;
        assert!(
            bass_ratio < 0.9 && high_ratio > 0.95 && bass_ratio < high_ratio,
            "floor after width: bass_ratio={bass_ratio} high_ratio={high_ratio}"
        );
    }

    #[test]
    fn old_state_without_width_keeps_default_width() {
        let mut blob = Vec::new();
        blob.extend_from_slice(&1_u32.to_le_bytes());
        blob.extend_from_slice(&1_u32.to_le_bytes());
        blob.extend_from_slice(&0.5_f64.to_le_bytes());
        let params = HelmiraParams::default();
        assert!(decode_state(&params, &blob));
        assert_eq!(params.get_plain(1), Some(0.5));
        assert_eq!(params.get_plain(206), Some(100.0));
    }

    #[test]
    fn unison_spread_zero_matches_mono_path() {
        let (left, right) = render_unison_spread(0.0);
        assert!(left.iter().zip(&right).all(|(l, r)| (l - r).abs() < 1e-5));
        // Dual-mono center must keep full lane level (not equal-power 1/sqrt(2)).
        assert!(left.iter().any(|sample| sample.abs() > 0.05));
    }

    #[test]
    fn unison_spread_full_widens_vs_center() {
        let (center_l, center_r) = render_unison_spread(0.0);
        let (wide_l, wide_r) = render_unison_spread(1.0);
        assert!(stereo_width(&wide_l, &wide_r) > stereo_width(&center_l, &center_r));
    }

    #[test]
    fn unison_spread_non_finite_treated_as_zero() {
        let (zero_l, zero_r) = render_unison_spread(0.0);
        let (nan_l, nan_r) = render_unison_spread(f64::NAN);
        assert!(
            zero_l
                .iter()
                .zip(nan_l)
                .all(|(a, b)| a.to_bits() == b.to_bits())
        );
        assert!(
            zero_r
                .iter()
                .zip(nan_r)
                .all(|(a, b)| a.to_bits() == b.to_bits())
        );
    }

    fn render_arp_chord(arp_on: f64, keys: &[i16], frames: usize) -> (Vec<f32>, Vec<f32>) {
        let params = HelmiraParams::default();
        instant_amp(&params);
        params.set_plain(6, 1.0);
        params.set_plain(9, 4.0);
        params.set_plain(10, 0.0);
        params.set_plain(14, 0.0);
        params.set_plain(17, 0.0);
        params.set_plain(178, arp_on);
        params.set_plain(179, 4.0);
        params.set_plain(180, 0.0);
        let mut state = Helmira::init(&params, 48_000.0);
        let mut notes = NoteBuffer::new();
        for &key in keys {
            notes.push(NoteEvent::on(0, i32::from(key), key, 1.0));
        }
        let (left, right, _) = render_block(&mut state, &params, notes, frames, 48_000.0);
        (left, right)
    }

    #[test]
    fn arp_off_keeps_direct_note_polyphony() {
        let chord = render_arp_chord(0.0, &[60, 64], 1024);
        let single = render_arp_chord(0.0, &[60], 1024);
        assert!(
            chord
                .0
                .iter()
                .zip(single.0)
                .any(|(chord, single)| (chord - single).abs() > 1e-6)
        );
    }

    #[test]
    fn arp_on_does_not_hold_host_chord_as_poly() {
        let chord = render_arp_chord(0.0, &[60, 64], 4096);
        let arpeggiated = render_arp_chord(1.0, &[60, 64], 4096);
        assert!(arpeggiated.0.iter().any(|sample| sample.abs() > 1e-6));
        assert!(
            chord
                .0
                .iter()
                .zip(arpeggiated.0)
                .any(|(chord, arp)| (chord - arp).abs() > 1e-6)
        );
    }

    #[test]
    fn arp_on_with_one_key_is_audible() {
        let (left, right) = render_arp_chord(1.0, &[60], 1024);
        assert!(
            left.iter()
                .chain(right.iter())
                .any(|sample| sample.abs() > 1e-6)
        );
    }

    #[test]
    fn arp_enabled_while_note_held_releases_original_voice() {
        let params = HelmiraParams::default();
        instant_amp(&params);
        params.set_plain(6, 1.0);
        params.set_plain(9, 4.0);
        params.set_plain(10, 0.0);
        params.set_plain(14, 0.0);
        params.set_plain(17, 0.0);
        let mut state = Helmira::init(&params, 48_000.0);
        let mut notes = NoteBuffer::new();
        notes.push(NoteEvent::on(0, 1, 60, 1.0));
        let _ = render_block(&mut state, &params, notes, 1024, 48_000.0);
        params.set_plain(178, 1.0);
        let _ = render_block(&mut state, &params, NoteBuffer::new(), 1024, 48_000.0);
        let mut notes = NoteBuffer::new();
        notes.push(NoteEvent::off(0, 1, 60, 0.0));
        let (left, right, _) = render_block(&mut state, &params, notes, 4096, 48_000.0);
        assert!(
            left[2048..]
                .iter()
                .chain(&right[2048..])
                .all(|s| s.abs() < 1e-6)
        );
    }

    #[test]
    fn arp_on_is_chunked_for_sample_accurate_host_automation() {
        let info = HelmiraParams::default()
            .param_infos()
            .into_iter()
            .find(|info| info.id == 178)
            .expect("Arp On");
        assert!(
            info.flags.contains(ParamFlags::CHUNKED),
            "AURA splits process on CHUNKED params so Arp On edges land at event time"
        );
    }

    #[test]
    fn host_modulatable_core_params_are_not_chunked() {
        // Bitwig floods PARAM_MOD on these. CHUNKED would 1-sample-split process().
        const NOT_CHUNKED: &[u32] = &[1, 6, 7, 10, 11, 36, 37, 38, 143, 144, 146, 147];
        let params = HelmiraParams::default();
        for info in params.param_infos() {
            if NOT_CHUNKED.contains(&info.id) {
                assert!(
                    !info.flags.contains(ParamFlags::CHUNKED),
                    "id {} must not be CHUNKED (Bitwig PARAM_MOD)",
                    info.id
                );
            }
        }
    }

    #[test]
    fn arp_off_edge_silences_arp_voice() {
        let params = HelmiraParams::default();
        instant_amp(&params);
        params.set_plain(6, 1.0);
        params.set_plain(9, 4.0);
        params.set_plain(10, 0.0);
        params.set_plain(14, 0.0);
        params.set_plain(17, 0.0);
        params.set_plain(178, 1.0);
        params.set_plain(179, 4.0);
        params.set_plain(180, 0.0);
        let mut state = Helmira::init(&params, 48_000.0);
        let mut notes = NoteBuffer::new();
        notes.push(NoteEvent::on(0, 1, 60, 1.0));
        let _ = render_block(&mut state, &params, notes, 1024, 48_000.0);
        params.set_plain(178, 0.0);
        let (left, right, _) = render_block(&mut state, &params, NoteBuffer::new(), 1024, 48_000.0);
        assert!(left.iter().chain(right.iter()).all(|sample| *sample == 0.0));
    }

    fn render_filter_case(params: &HelmiraParams) -> Vec<f32> {
        instant_amp(params);
        params.set_plain(6, 1.0);
        params.set_plain(9, 4.0);
        params.set_plain(10, 0.0);
        params.set_plain(14, 0.0);
        params.set_plain(17, 0.0);
        let mut state = Helmira::init(params, 48_000.0);
        let mut notes = NoteBuffer::new();
        notes.push(NoteEvent::on(0, 1, 69, 1.0));
        render_block(&mut state, params, notes, 1024, 48_000.0).0
    }

    fn stereo_peak(left: &[f32], right: &[f32]) -> f32 {
        left.iter()
            .copied()
            .chain(right.iter().copied())
            .map(f32::abs)
            .fold(0.0, f32::max)
    }

    /// mono FX must not ratio-blow stereo when unison spread is open.
    /// Old path: L/R *= filter(mix)/mix → zero-cross / image mismatch → overdrive.
    #[test]
    fn filter_with_unison_spread_peak_stays_sane() {
        let params = HelmiraParams::default();
        instant_amp(&params);
        params.set_plain(6, 1.0);
        params.set_plain(9, 4.0);
        params.set_plain(10, 0.0);
        params.set_plain(14, 0.0);
        params.set_plain(17, 0.0);
        params.set_plain(22, 7.0); // unison voices
        params.set_plain(23, 10.0); // detune
        params.set_plain(175, 1.0); // full spread
        params.set_plain(142, 1.0); // filter on
        params.set_plain(143, 72.0);
        params.set_plain(144, 0.2);
        let mut state = Helmira::init(&params, 48_000.0);
        let mut notes = NoteBuffer::new();
        notes.push(NoteEvent::on(0, 1, 69, 1.0));
        let (left, right, _) = render_block(&mut state, &params, notes, 2048, 48_000.0);
        assert!(left.iter().chain(&right).all(|s| s.is_finite()));
        let peak = stereo_peak(&left, &right);
        assert!(peak > 1e-4, "must be audible");
        // Master 0.8 + osc vol; sane voice path stays well under hard clip stack.
        assert!(
            peak < 4.0,
            "spread+filter peak {peak} looks like mono/stereo ratio blow-up"
        );
    }

    fn differentiated_energy(samples: &[f32]) -> f32 {
        samples
            .windows(2)
            .map(|pair| (pair[1] - pair[0]).abs())
            .sum::<f32>()
            / (samples.len() - 1) as f32
    }

    #[test]
    fn filter_off_matches_prefilter_dry_energy() {
        let dry = render_filter_case(&HelmiraParams::default());
        let repeated = render_filter_case(&HelmiraParams::default());
        assert!(dry.iter().all(|sample| sample.is_finite()));
        assert!(dry.iter().any(|sample| sample.abs() > 1e-6));
        assert!(
            dry.iter()
                .zip(repeated)
                .all(|(a, b)| a.to_bits() == b.to_bits())
        );
    }

    fn energy(samples: &[f32]) -> f32 {
        samples.iter().map(|sample| sample * sample).sum()
    }

    fn open_filter_params() -> HelmiraParams {
        let params = HelmiraParams::default();
        instant_amp(&params);
        params.set_plain(6, 1.0);
        params.set_plain(9, 4.0);
        params.set_plain(10, 0.0);
        params.set_plain(17, 0.0);
        params.set_plain(142, 1.0);
        params.set_plain(143, 127.0);
        params.set_plain(144, 0.0);
        params.set_plain(147, 0.0);
        params.set_plain(148, 0.0);
        params.set_plain(186, 0.0);
        params.set_plain(207, 0.0);
        params
    }

    fn dry_filter_params() -> HelmiraParams {
        let params = open_filter_params();
        params.set_plain(142, 0.0);
        params
    }

    fn assert_oversampler_latency(wet: &[f32], dry: &[f32], expect_delay: bool) {
        let early = energy(&wet[..32]);
        let dry_early = energy(&dry[..32]);
        let later = energy(&wet[80..160]);
        assert!(wet.iter().all(|sample| sample.is_finite()));
        if expect_delay {
            assert!(
                early < dry_early * 0.05,
                "early energy {early} should sit behind 2x conversion latency (dry {dry_early})"
            );
            assert!(later > early * 8.0, "later energy {later} vs early {early}");
        } else {
            assert!(
                early > dry_early * 0.3,
                "linear/host-rate path must not sit behind 63-sample FIR (early {early}, dry {dry_early})"
            );
        }
    }

    #[test]
    fn linear_svf_filter_on_has_no_oversampler_latency() {
        let dry = render_filter_case(&dry_filter_params());
        let wet = render_filter_case(&open_filter_params());
        assert_oversampler_latency(&wet, &dry, false);
    }

    #[test]
    fn tanh_on_has_no_oversampler_latency() {
        let wet_params = open_filter_params();
        wet_params.set_plain(186, 1.0);
        let dry = render_filter_case(&dry_filter_params());
        let wet = render_filter_case(&wet_params);
        // Slice 1b: Drive/Tanh uses 1st-order ADAA at host rate, not 2× FIR.
        assert_oversampler_latency(&wet, &dry, false);
    }

    #[test]
    fn cascade_24db_has_no_oversampler_latency() {
        let wet_params = open_filter_params();
        wet_params.set_plain(148, 1.0);
        let dry = render_filter_case(&dry_filter_params());
        let wet = render_filter_case(&wet_params);
        // Slice 1b: cascade interstage tanh is ADAA'd at host rate.
        assert_oversampler_latency(&wet, &dry, false);
    }

    #[test]
    fn moog_has_no_oversampler_latency() {
        let wet_params = open_filter_params();
        wet_params.set_plain(207, 1.0);
        let dry = render_filter_case(&dry_filter_params());
        let wet = render_filter_case(&wet_params);
        // AURA Moog stage-3 ADAA @ host rate; no 2× FIR.
        assert_oversampler_latency(&wet, &dry, false);
    }

    #[test]
    fn steiner_linear_has_no_oversampler_latency() {
        let wet_params = open_filter_params();
        wet_params.set_plain(207, 2.0);
        let dry = render_filter_case(&dry_filter_params());
        let wet = render_filter_case(&wet_params);
        assert_oversampler_latency(&wet, &dry, false);
    }

    #[test]
    fn brightness_filter_off_has_no_oversampler_latency() {
        let dry_params = dry_filter_params();
        let dry = render_filter_case(&dry_params);
        let mut state = Helmira::init(&dry_params, 48_000.0);
        let mut notes = NoteBuffer::new();
        notes.push(NoteEvent::on(0, 1, 69, 1.0));
        notes.push(NoteEvent {
            sample_offset: 0,
            note_id: 1,
            port_index: 0,
            channel: 0,
            key: 69,
            kind: NoteEventKind::Expression {
                id: NoteExpression::Brightness,
                value: 1.0,
            },
        });
        let (wet, _, _) = render_block(&mut state, &dry_params, notes, 1024, 48_000.0);
        assert_oversampler_latency(&wet, &dry, false);
    }

    #[test]
    fn tanh_toggle_mid_note_stays_finite_and_audible() {
        let params = open_filter_params();
        let mut state = Helmira::init(&params, 48_000.0);
        let mut notes = NoteBuffer::new();
        notes.push(NoteEvent::on(0, 1, 69, 1.0));
        let (first, _, _) = render_block(&mut state, &params, notes, 256, 48_000.0);
        params.set_plain(186, 1.0);
        let (with_tanh, _, _) = render_block(&mut state, &params, NoteBuffer::new(), 256, 48_000.0);
        params.set_plain(186, 0.0);
        let (after, _, _) = render_block(&mut state, &params, NoteBuffer::new(), 256, 48_000.0);
        for block in [&first, &with_tanh, &after] {
            assert!(block.iter().all(|sample| sample.is_finite()));
        }
        assert!(after.iter().any(|sample| sample.abs() > 1e-4));
    }

    #[test]
    fn wide_unison_side_is_filtered_by_all_styles_and_engines() {
        for (engine, style) in [(0.0, 0.0), (0.0, 1.0), (0.0, 2.0), (1.0, 0.0), (2.0, 0.0)] {
            let render = |cutoff| {
                let params = HelmiraParams::default();
                instant_amp(&params);
                for (id, value) in [
                    (6, 1.0),
                    (9, 4.0),
                    (10, 0.0),
                    (14, 0.0),
                    (17, 0.0),
                    (22, 5.0),
                    (23, 20.0),
                    (175, 1.0),
                    (142, 1.0),
                    (143, cutoff),
                    (144, 0.0),
                    (207, engine),
                    (148, style),
                ] {
                    params.set_plain(id, value);
                }
                let mut state = Helmira::init(&params, 48_000.0);
                let mut notes = NoteBuffer::new();
                notes.push(NoteEvent::on(0, 1, 69, 1.0));
                let (l, r, _) = render_block(&mut state, &params, notes, 4096, 48_000.0);
                l.iter()
                    .zip(r)
                    .skip(1024)
                    .map(|(l, r)| (l - r).powi(2))
                    .sum::<f32>()
            };
            // Low shelf at resonance zero cuts -24 dB: high cutoff attenuates
            // the whole oscillator band, low cutoff leaves it largely untouched.
            let (open, closed) = if style == 2.0 {
                (render(28.0), render(127.0))
            } else {
                (render(127.0), render(28.0))
            };
            assert!(open > 1e-6);
            assert!(
                closed < open * 0.05,
                "engine {engine}, style {style}: closed={closed}, open={open}"
            );
        }
    }

    #[test]
    fn filter_on_lowpass_reduces_high_harmonic_energy() {
        let low = HelmiraParams::default();
        low.set_plain(142, 1.0);
        low.set_plain(143, 40.0);
        low.set_plain(144, 0.0);
        low.set_plain(146, 0.0);
        let high = HelmiraParams::default();
        high.set_plain(142, 1.0);
        high.set_plain(143, 100.0);
        high.set_plain(144, 0.0);
        high.set_plain(146, 0.0);
        let low = render_filter_case(&low);
        let high = render_filter_case(&high);
        assert!(low.iter().all(|sample| sample.is_finite()));
        assert!(differentiated_energy(&low) < differentiated_energy(&high));
    }

    #[test]
    fn filter_engine_state_roundtrip() {
        let source = HelmiraParams::default();
        assert_eq!(source.get_plain(207), Some(0.0));
        let info = source
            .param_infos()
            .into_iter()
            .find(|i| i.id == 207)
            .unwrap();
        assert_eq!(info.name, "Filter Engine");
        assert_eq!(info.range.min(), 0.0);
        assert_eq!(info.range.max(), 2.0);
        source.set_plain(207, 2.0);
        let restored = HelmiraParams::default();
        assert!(decode_state(&restored, &encode_state(&source)));
        assert_eq!(restored.get_plain(207), Some(2.0));
        source.set_plain(207, 1.0);
        let restored_mg = HelmiraParams::default();
        assert!(decode_state(&restored_mg, &encode_state(&source)));
        assert_eq!(restored_mg.get_plain(207), Some(1.0));
    }

    fn render_filter_engine(engine: f64, blend: f64, resonance: f64) -> Vec<f32> {
        let params = HelmiraParams::default();
        params.set_plain(142, 1.0);
        params.set_plain(143, 64.0);
        params.set_plain(144, resonance);
        params.set_plain(146, blend);
        params.set_plain(207, engine);
        render_filter_case(&params)
    }

    #[test]
    fn filter_engine_moog_differs_and_ignores_blend() {
        let svf = render_filter_engine(0.0, 0.0, 0.5);
        let moog = render_filter_engine(1.0, 0.0, 0.5);
        assert!(svf.iter().zip(&moog).any(|(a, b)| (a - b).abs() > 1e-4));
        assert_eq!(moog, render_filter_engine(1.0, 2.0, 0.5));
        let high = render_filter_engine(1.0, 0.0, 1.0);
        let zero = render_filter_engine(1.0, 0.0, 0.0);
        assert!(high.iter().all(|x| x.is_finite() && x.abs() < 100.0));
        assert!(high.iter().zip(zero).any(|(a, b)| (a - b).abs() > 1e-4));
    }

    #[test]
    fn filter_engine_moog_passband_level_is_comparable_to_svf() {
        fn rms(samples: &[f32]) -> f64 {
            let settled = &samples[samples.len() / 2..];
            (settled.iter().map(|&x| f64::from(x).powi(2)).sum::<f64>() / settled.len() as f64)
                .sqrt()
        }
        let mut ratios = Vec::new();
        for cutoff in [88.0, 100.0, 112.0] {
            // At extreme resonance the two topologies emphasize different harmonics;
            // compare ordinary passband levels here, with extremes covered separately.
            for resonance in [0.0, 0.25, 0.5] {
                let params = HelmiraParams::default();
                params.set_plain(142, 1.0);
                params.set_plain(143, cutoff);
                params.set_plain(144, resonance);
                params.set_plain(146, 0.0);
                params.set_plain(148, 1.0); // Compare both engines as 24 dB lowpasses.
                let svf = rms(&render_filter_case(&params));
                params.set_plain(207, 1.0);
                let moog = rms(&render_filter_case(&params));
                let ratio = moog / svf;
                eprintln!("cutoff={cutoff} resonance={resonance}: MG/SVF RMS={ratio:.3}");
                ratios.push(ratio);
            }
        }
        assert!(
            ratios.iter().all(|r| (0.7..=1.5).contains(r)),
            "MG/SVF ratios: {ratios:?}"
        );
    }

    #[test]
    fn filter_engine_moog_ignores_style_and_shelf_but_keeps_drive_and_dsc() {
        let params = HelmiraParams::default();
        params.set_plain(142, 1.0);
        params.set_plain(143, 64.0);
        params.set_plain(207, 1.0);
        let base = render_filter_case(&params);
        params.set_plain(148, 2.0);
        params.set_plain(149, 2.0);
        assert_eq!(base, render_filter_case(&params));
        params.set_plain(147, 12.0);
        params.set_plain(186, 1.0);
        let driven = render_filter_case(&params);
        assert!(base.iter().zip(&driven).any(|(a, b)| (a - b).abs() > 1e-4));
        params.set_plain(186, 0.0);
        let linear = render_filter_case(&params);
        assert!(driven.iter().zip(linear).any(|(a, b)| (a - b).abs() > 1e-4));
        params.set_plain(142, 0.0);
        let bypass = render_filter_case(&params);
        params.set_plain(207, 0.0);
        assert_eq!(bypass, render_filter_case(&params));
    }

    #[test]
    fn filter_engine_moog_high_resonance_cutoff_extremes_stay_finite() {
        for cutoff in [28.0, 64.0, 100.0, 127.0] {
            let params = HelmiraParams::default();
            params.set_plain(142, 1.0);
            params.set_plain(143, cutoff);
            params.set_plain(144, 1.0);
            params.set_plain(147, 20.0);
            params.set_plain(207, 1.0);
            assert!(
                render_filter_case(&params)
                    .iter()
                    .all(|x| x.is_finite() && x.abs() < 100.0),
                "cutoff {cutoff}"
            );
        }
    }

    #[test]
    fn filter_engine_sal_differs_from_svf_and_mg_and_follows_blend() {
        let svf = render_filter_engine(0.0, 0.0, 0.5);
        let moog = render_filter_engine(1.0, 0.0, 0.5);
        let sal = render_filter_engine(2.0, 0.0, 0.5);
        assert!(svf.iter().zip(&sal).any(|(a, b)| (a - b).abs() > 1e-4));
        assert!(moog.iter().zip(&sal).any(|(a, b)| (a - b).abs() > 1e-4));
        let sal_hp = render_filter_engine(2.0, 2.0, 0.5);
        assert!(sal.iter().zip(&sal_hp).any(|(a, b)| (a - b).abs() > 1e-4));
        assert!(sal.iter().all(|x| x.is_finite() && x.abs() < 100.0));
        // Host/automation values near 2 round onto SAL, not MG.
        assert_eq!(sal, render_filter_engine(1.7, 0.0, 0.5));
    }

    #[test]
    fn filter_engine_sal_ignores_style_and_shelf_but_keeps_drive_and_dsc() {
        let params = HelmiraParams::default();
        params.set_plain(142, 1.0);
        params.set_plain(143, 64.0);
        params.set_plain(207, 2.0);
        let base = render_filter_case(&params);
        params.set_plain(148, 2.0);
        params.set_plain(149, 2.0);
        assert_eq!(base, render_filter_case(&params));
        params.set_plain(147, 12.0);
        params.set_plain(186, 1.0);
        let driven = render_filter_case(&params);
        assert!(base.iter().zip(&driven).any(|(a, b)| (a - b).abs() > 1e-4));
        params.set_plain(186, 0.0);
        let linear = render_filter_case(&params);
        assert!(driven.iter().zip(linear).any(|(a, b)| (a - b).abs() > 1e-4));
        params.set_plain(142, 0.0);
        let bypass = render_filter_case(&params);
        params.set_plain(207, 0.0);
        assert_eq!(bypass, render_filter_case(&params));
    }

    #[test]
    fn filter_engine_sal_high_resonance_cutoff_extremes_stay_finite() {
        for cutoff in [28.0, 64.0, 100.0, 127.0] {
            let params = HelmiraParams::default();
            params.set_plain(142, 1.0);
            params.set_plain(143, cutoff);
            params.set_plain(144, 1.0);
            params.set_plain(146, 2.0);
            params.set_plain(147, 20.0);
            params.set_plain(207, 2.0);
            assert!(
                render_filter_case(&params)
                    .iter()
                    .all(|x| x.is_finite() && x.abs() < 100.0),
                "cutoff {cutoff}"
            );
        }
    }

    fn render_filter_style(style: f64, drive: f64, shelf: f64) -> Vec<f32> {
        let params = HelmiraParams::default();
        params.set_plain(142, 1.0);
        params.set_plain(143, 64.0);
        // Resonance drives SVF Q and (style SH) shelf gain dB — keep non-mid for audible shelf.
        params.set_plain(144, 0.85);
        params.set_plain(146, 0.5);
        params.set_plain(147, drive);
        params.set_plain(148, style);
        params.set_plain(149, shelf);
        render_filter_case(&params)
    }

    fn render_filter_shelf(resonance: f64) -> Vec<f32> {
        let params = HelmiraParams::default();
        params.set_plain(142, 1.0);
        params.set_plain(143, 64.0);
        params.set_plain(144, resonance);
        params.set_plain(147, 0.0);
        params.set_plain(148, 2.0);
        params.set_plain(149, 2.0);
        render_filter_case(&params)
    }

    #[test]
    fn filter_drive_changes_timbre() {
        let clean = render_filter_style(0.0, 0.0, 0.0);
        let driven = render_filter_style(0.0, 12.0, 0.0);
        assert!(clean.iter().zip(driven).any(|(a, b)| (a - b).abs() > 1e-6));
    }

    #[test]
    fn filter_tanh_can_be_bypassed_without_disabling_drive() {
        let on = HelmiraParams::default();
        on.set_plain(142, 1.0);
        on.set_plain(143, 64.0);
        on.set_plain(147, 12.0);
        on.set_plain(186, 1.0);
        assert_eq!(on.get_plain(186), Some(1.0));
        let off = HelmiraParams::default();
        off.set_plain(142, 1.0);
        off.set_plain(143, 64.0);
        off.set_plain(147, 12.0);
        off.set_plain(186, 0.0);
        let on_audio = render_filter_case(&on);
        let off_audio = render_filter_case(&off);
        assert!(off_audio.iter().all(|sample| sample.is_finite()));
        assert!(
            on_audio
                .iter()
                .zip(off_audio)
                .any(|(a, b)| (a - b).abs() > 1e-6)
        );
    }

    #[test]
    fn soft_clip_changes_both_stereo_filter_inputs_with_drive() {
        let render = |engine, style, drive, clip| {
            let params = HelmiraParams::default();
            instant_amp(&params);
            for (id, value) in [
                (6, 1.0),
                (9, 0.0),
                (10, 0.0),
                (14, 0.0),
                (17, 0.0),
                (22, 3.0),
                (23, 40.0),
                (175, 1.0),
                (142, 1.0),
                (143, 112.0),
                (144, 0.5),
                (147, drive),
                (148, style),
                (149, 1.0),
                (186, clip),
                (207, engine),
                (150, 0.0),
                (158, 0.0),
                (161, 0.0),
                (165, 0.0),
                (171, 0.0),
            ] {
                params.set_plain(id, value);
            }
            let mut state = Helmira::init(&params, 48_000.0);
            let mut notes = NoteBuffer::new();
            notes.push(NoteEvent::on(0, 1, 69, 1.0));
            let (left, right, _) = render_block(&mut state, &params, notes, 8192, 48_000.0);
            (left, right)
        };
        for (engine, style) in [(0.0, 0.0), (0.0, 1.0), (0.0, 2.0), (1.0, 1.0)] {
            for drive in [0.0, 18.0] {
                let dry = render(engine, style, drive, 0.0);
                let wet = render(engine, style, drive, 1.0);
                for (channel, (dry, wet)) in
                    [(&dry.0, &wet.0), (&dry.1, &wet.1)].into_iter().enumerate()
                {
                    assert!(dry.iter().chain(wet).all(|v| v.is_finite()));
                    let energy: f32 = dry[4096..].iter().map(|v| v * v).sum();
                    let difference: f32 = dry[4096..]
                        .iter()
                        .zip(&wet[4096..])
                        .map(|(a, b)| (a - b).powi(2))
                        .sum();
                    assert!(energy > 1e-6);
                    let relative_difference = (difference / energy).sqrt();
                    eprintln!(
                        "DSC engine={engine} style={style} drive={drive} channel={channel}: difference={relative_difference:.4}"
                    );
                    if drive == 18.0 {
                        assert!(relative_difference > 0.01);
                    }
                }
            }
        }
    }

    #[test]
    fn filter_style_24db_differs_from_12db() {
        let twelve = render_filter_style(0.0, 0.0, 0.0);
        let twenty_four = render_filter_style(1.0, 0.0, 0.0);
        assert!(
            twelve
                .iter()
                .zip(twenty_four)
                .any(|(a, b)| (a - b).abs() > 1e-6)
        );
    }

    #[test]
    fn filter_shelf_modes_run_finite_and_differ() {
        let modes: Vec<_> = (0..=2)
            .map(|shelf| render_filter_style(2.0, 8.0, f64::from(shelf)))
            .collect();
        for samples in &modes {
            assert!(samples.iter().all(|sample| sample.is_finite()));
            assert!(samples.iter().any(|sample| sample.abs() > 1e-6));
        }
        assert!(
            modes[0]
                .iter()
                .zip(&modes[1])
                .any(|(a, b)| (a - b).abs() > 1e-6)
        );
        assert!(
            modes[1]
                .iter()
                .zip(&modes[2])
                .any(|(a, b)| (a - b).abs() > 1e-6)
        );
    }

    /// Helm SH style: shelf gain comes from resonance (−24…+24 dB), not filter_drive.
    /// Drive=0 + high resonance must still change the signal (old bug: gain always 0 dB → transparent).
    #[test]
    fn filter_shelf_resonance_sets_gain_even_with_drive_zero() {
        let render = |res: f64| {
            let params = HelmiraParams::default();
            instant_amp(&params);
            params.set_plain(6, 1.0);
            params.set_plain(9, 4.0);
            params.set_plain(10, 0.0);
            params.set_plain(14, 0.0);
            params.set_plain(17, 0.0);
            params.set_plain(142, 1.0);
            params.set_plain(143, 72.0);
            params.set_plain(144, res);
            params.set_plain(147, 0.0); // drive 0 — must still shelf via resonance
            params.set_plain(148, 2.0); // SH
            params.set_plain(149, 2.0); // high shelf
            let mut state = Helmira::init(&params, 48_000.0);
            let mut notes = NoteBuffer::new();
            notes.push(NoteEvent::on(0, 1, 69, 1.0));
            render_block(&mut state, &params, notes, 2048, 48_000.0).0
        };
        let low = render(0.0);
        let high = render(1.0);
        assert!(low.iter().chain(&high).all(|s| s.is_finite()));
        assert!(
            low.iter().zip(&high).any(|(a, b)| (a - b).abs() > 1e-4),
            "SH high shelf with resonance 0 vs 1 must differ at drive 0"
        );
    }

    #[test]
    fn filter_shelf_low_vs_high_differ_at_same_res() {
        let low = render_filter_style(2.0, 0.0, 0.0);
        let high = render_filter_style(2.0, 0.0, 2.0);
        assert!(
            low.iter().zip(&high).any(|(a, b)| (a - b).abs() > 1e-4),
            "low and high SH shelves should differ at equal resonance and zero drive"
        );
    }

    #[test]
    fn filter_shelf_mid_resonance_between_extremes_energy() {
        let energy = |samples: &[f32]| samples.iter().map(|sample| sample * sample).sum::<f32>();
        let low = energy(&render_filter_shelf(0.0));
        let mid = energy(&render_filter_shelf(0.5));
        let high = energy(&render_filter_shelf(1.0));
        assert!(
            low < mid && mid < high,
            "high-shelf energy should increase with resonance: {low}, {mid}, {high}"
        );
    }

    fn render_stutter_case(on: f64) -> Vec<f32> {
        let params = HelmiraParams::default();
        instant_amp(&params);
        params.set_plain(6, 1.0);
        params.set_plain(9, 4.0);
        params.set_plain(10, 0.0);
        params.set_plain(14, 0.0);
        params.set_plain(17, 0.0);
        params.set_plain(150, on);
        params.set_plain(151, 7.0);
        params.set_plain(152, 0.0);
        params.set_plain(154, 4.0);
        params.set_plain(155, 0.0);
        let mut state = Helmira::init(&params, 48_000.0);
        let mut notes = NoteBuffer::new();
        notes.push(NoteEvent::on(0, 1, 69, 1.0));
        render_block(&mut state, &params, notes, 4096, 48_000.0).0
    }

    fn render_formant_case(on: f64, x: f64, y: f64) -> Vec<f32> {
        let params = HelmiraParams::default();
        instant_amp(&params);
        params.set_plain(6, 1.0);
        params.set_plain(9, 4.0);
        params.set_plain(10, 0.0);
        params.set_plain(14, 0.0);
        params.set_plain(17, 0.0);
        params.set_plain(158, on);
        params.set_plain(159, x);
        params.set_plain(160, y);
        let mut state = Helmira::init(&params, 48_000.0);
        let mut notes = NoteBuffer::new();
        notes.push(NoteEvent::on(0, 1, 69, 1.0));
        render_block(&mut state, &params, notes, 4096, 48_000.0).0
    }

    #[test]
    fn formant_on_changes_timbre() {
        let dry = render_formant_case(0.0, 0.5, 0.5);
        let wet = render_formant_case(1.0, 0.0, 0.0);
        assert!(dry.iter().zip(wet).any(|(a, b)| (a - b).abs() > 1e-6));
    }

    #[test]
    fn formant_on_keeps_usable_level_vs_dry() {
        let dry = render_formant_case(0.0, 0.5, 0.5);
        let energy = |s: &[f32]| s.iter().map(|x| x * x).sum::<f32>();
        let peak = |s: &[f32]| s.iter().map(|x| x.abs()).fold(0.0_f32, f32::max);
        let ed = energy(&dry).max(1e-12);
        let pd = peak(&dry).max(1e-12);
        // Corners A/I were ~0.15–0.20 energy with √Q-only makeup — too quiet in DAW.
        for (label, x, y) in [
            ("center", 0.5, 0.5),
            ("A", 0.0, 0.0),
            ("E", 1.0, 0.0),
            ("O", 0.0, 1.0),
            ("I", 1.0, 1.0),
        ] {
            let wet = render_formant_case(1.0, x, y);
            let ew = energy(&wet);
            let pw = peak(&wet);
            assert!(
                ew / ed > 0.55,
                "formant {label} wet energy too low: ratio {}",
                ew / ed
            );
            assert!(
                pw / pd > 0.55,
                "formant {label} wet peak too low: ratio {}",
                pw / pd
            );
            assert!(
                ew / ed < 6.0,
                "formant {label} wet energy too loud: ratio {}",
                ew / ed
            );
            assert!(
                pw / pd < 4.0,
                "formant {label} wet peak too loud: ratio {}",
                pw / pd
            );
            assert!(
                wet.iter().all(|s| s.is_finite()),
                "formant {label} non-finite"
            );
        }
    }

    #[test]
    fn formant_off_bypasses_processing() {
        let a = render_formant_case(0.0, 0.0, 0.0);
        let b = render_formant_case(0.0, 1.0, 1.0);
        assert!(a.iter().zip(b).all(|(a, b)| a.to_bits() == b.to_bits()));
    }

    fn render_distortion_case(on: f64, kind: f64, drive: f64, mix: f64) -> Vec<f32> {
        let params = HelmiraParams::default();
        params.set_plain(142, 0.0);
        params.set_plain(150, 0.0);
        params.set_plain(158, 0.0);
        params.set_plain(161, on);
        params.set_plain(162, kind);
        params.set_plain(163, drive);
        params.set_plain(164, mix);
        render_filter_case(&params)
    }

    #[test]
    fn distortion_off_dry() {
        let first = render_distortion_case(0.0, 0.0, 0.0, 1.0);
        let second = render_distortion_case(0.0, 2.0, 30.0, 0.0);
        assert!(
            first
                .iter()
                .zip(second)
                .all(|(a, b)| a.to_bits() == b.to_bits())
        );
    }

    #[test]
    fn distortion_soft_drive_changes_output() {
        let dry = render_distortion_case(0.0, 0.0, 0.0, 1.0);
        let driven = render_distortion_case(1.0, 0.0, 30.0, 1.0);
        assert!(dry.iter().zip(driven).any(|(a, b)| (a - b).abs() > 1e-6));
    }

    #[test]
    fn distortion_max_drive_stays_finite() {
        let output = render_distortion_case(1.0, 3.0, 30.0, 1.0);
        assert!(output.iter().all(|sample| sample.is_finite()));
    }

    #[test]
    fn distortion_type3_sinfold_differs_from_type2_wavefold() {
        let fold = render_distortion_case(1.0, 2.0, 12.0, 1.0);
        let sinf = render_distortion_case(1.0, 3.0, 12.0, 1.0);
        assert!(
            fold.iter().zip(&sinf).any(|(a, b)| (a - b).abs() > 1e-4),
            "type 3 SinFold must not alias type 2 WaveFold"
        );
        assert!(sinf.iter().all(|s| s.is_finite()));
    }

    fn render_delay_case(on: f64, feedback: f64, mix: f64) -> Vec<f32> {
        let params = HelmiraParams::default();
        params.set_plain(142, 0.0);
        params.set_plain(150, 0.0);
        params.set_plain(158, 0.0);
        params.set_plain(165, on);
        params.set_plain(166, feedback);
        params.set_plain(167, mix);
        params.set_plain(168, 5.0);
        params.set_plain(169, 0.0);
        render_filter_case(&params)
    }

    #[test]
    fn delay_off_dry() {
        let off = render_delay_case(0.0, 0.4, 0.5);
        let bypass = render_delay_case(0.0, -1.0, 1.0);
        assert!(
            off.iter()
                .zip(bypass)
                .all(|(a, b)| a.to_bits() == b.to_bits())
        );
    }

    #[test]
    fn delay_on_wet_changes_output() {
        let dry = render_delay_case(0.0, 0.4, 0.5);
        let wet = render_delay_case(1.0, 0.4, 0.5);
        assert!(dry.iter().zip(wet).any(|(a, b)| (a - b).abs() > 1e-6));
    }

    #[test]
    fn delay_feedback_extreme_stays_finite() {
        let output = render_delay_case(1.0, 1.0, 1.0);
        assert!(output.iter().all(|sample| sample.is_finite()));
    }

    fn render_reverb_case(on: f64, damping: f64, mix: f64, feedback: f64) -> Vec<f32> {
        let params = HelmiraParams::default();
        params.set_plain(142, 0.0);
        params.set_plain(150, 0.0);
        params.set_plain(158, 0.0);
        params.set_plain(161, 0.0);
        params.set_plain(165, 0.0);
        params.set_plain(171, on);
        params.set_plain(172, damping);
        params.set_plain(173, mix);
        params.set_plain(174, feedback);
        render_filter_case(&params)
    }

    #[test]
    fn reverb_off_dry() {
        let off = render_reverb_case(0.0, 0.0, 0.0, 0.8);
        let bypass = render_reverb_case(0.0, 1.0, 1.0, 1.0);
        assert!(
            off.iter()
                .zip(bypass)
                .all(|(a, b)| a.to_bits() == b.to_bits())
        );
    }

    #[test]
    fn reverb_on_changes_output() {
        let dry = render_reverb_case(0.0, 0.5, 0.5, 0.9);
        let wet = render_reverb_case(1.0, 0.5, 1.0, 0.95);
        assert!(dry.iter().zip(wet).any(|(a, b)| (a - b).abs() > 1e-6));
    }

    #[test]
    fn reverb_live_damping_changes_tail_without_reinit() {
        fn render(change_damping: bool) -> Vec<f32> {
            let params = HelmiraParams::default();
            instant_amp(&params);
            params.set_plain(6, 1.0);
            params.set_plain(9, 4.0);
            params.set_plain(10, 0.0);
            params.set_plain(14, 0.0);
            params.set_plain(17, 0.0);
            params.set_plain(142, 0.0);
            params.set_plain(150, 0.0);
            params.set_plain(158, 0.0);
            params.set_plain(161, 0.0);
            params.set_plain(165, 0.0);
            params.set_plain(171, 1.0);
            params.set_plain(172, 0.0);
            params.set_plain(173, 1.0);
            params.set_plain(174, 0.95);
            let mut state = Helmira::init(&params, 48_000.0);
            let mut notes = NoteBuffer::new();
            notes.push(NoteEvent::on(0, 1, 69, 1.0));
            let first = render_block(&mut state, &params, notes, 1024, 48_000.0).0;
            if change_damping {
                params.set_plain(172, 1.0);
            }
            let second = render_block(&mut state, &params, NoteBuffer::new(), 4096, 48_000.0).0;
            first.into_iter().chain(second).collect()
        }

        let frozen = render(false);
        let changed = render(true);
        assert!(frozen.iter().any(|sample| sample.abs() > 1e-6));
        assert!(frozen.iter().all(|sample| sample.is_finite()));
        assert!(changed.iter().all(|sample| sample.is_finite()));
        assert!(
            frozen[1024..]
                .iter()
                .zip(&changed[1024..])
                .any(|(a, b)| (a - b).abs() > 1e-6)
        );
    }

    fn render_stutter_rates(on: f64, freq: f64, resample: f64) -> Vec<f32> {
        let params = HelmiraParams::default();
        instant_amp(&params);
        params.set_plain(6, 1.0);
        params.set_plain(9, 4.0);
        params.set_plain(10, 0.0);
        params.set_plain(14, 0.0);
        params.set_plain(17, 0.0);
        params.set_plain(150, on);
        params.set_plain(151, freq);
        params.set_plain(152, 0.0);
        params.set_plain(154, resample);
        params.set_plain(155, 0.0);
        let mut state = Helmira::init(&params, 48_000.0);
        let mut notes = NoteBuffer::new();
        notes.push(NoteEvent::on(0, 1, 69, 1.0));
        render_block(&mut state, &params, notes, 4096, 48_000.0).0
    }

    fn assert_voice_effects_process_stereo_side(formant: bool, stutter: bool) {
        for sr in [44_100.0, 48_000.0, 96_000.0] {
            for (filter_on, engine) in [(0.0, 0.0), (1.0, 0.0), (1.0, 1.0)] {
                let render = |wet: bool| {
                    let params = HelmiraParams::default();
                    instant_amp(&params);
                    for (id, value) in [
                        (6, 0.7),
                        (9, 4.0),
                        (10, 0.0),
                        (14, 0.0),
                        (17, 0.0),
                        (22, 3.0),
                        (23, 60.0),
                        (175, 1.0),
                        (142, filter_on),
                        (143, 96.0),
                        (144, 0.2),
                        (207, engine),
                        (150, if wet && stutter { 1.0 } else { 0.0 }),
                        (151, 7.0),
                        (152, 0.0),
                        (154, 0.0),
                        (155, 0.0),
                        (157, 0.25),
                        (158, if wet && formant { 1.0 } else { 0.0 }),
                        (159, 0.2),
                        (160, 0.8),
                        (161, 0.0),
                        (165, 0.0),
                        (171, 0.0),
                        (189, 0.0),
                        (206, 100.0),
                    ] {
                        params.set_plain(id, value);
                    }
                    let mut state = Helmira::init(&params, sr);
                    let mut notes = NoteBuffer::new();
                    notes.push(NoteEvent::on(0, 1, 60, 1.0));
                    let (left, right, _) = render_block(&mut state, &params, notes, 4096, sr);
                    (left, right)
                };
                let dry = render(false);
                let wet = render(true);
                let mut dry_side = 0.0;
                let mut wet_side = 0.0;
                let mut difference = 0.0;
                for frame in 1024..4096 {
                    let a = (dry.0[frame] - dry.1[frame]) * 0.5;
                    let b = (wet.0[frame] - wet.1[frame]) * 0.5;
                    assert!(a.is_finite() && b.is_finite());
                    dry_side += a * a;
                    wet_side += b * b;
                    difference += (a - b).powi(2);
                }
                assert!(dry_side > 1e-6 && wet_side > 1e-6, "stereo side was lost");
                assert!(
                    difference / dry_side > 0.001,
                    "effect left the side dry: formant={formant}, stutter={stutter}, sr={sr}, filter={filter_on}, engine={engine}, relative difference={}",
                    (difference / dry_side).sqrt()
                );
            }
        }
    }

    #[test]
    fn stereo_formant_processes_unison_side() {
        assert_voice_effects_process_stereo_side(true, false);
    }

    #[test]
    fn stereo_stutter_processes_unison_side() {
        assert_voice_effects_process_stereo_side(false, true);
    }

    #[test]
    fn stereo_stutter_and_formant_process_unison_side_in_series() {
        assert_voice_effects_process_stereo_side(true, true);
    }

    #[test]
    fn stutter_off_ignores_rate_params() {
        let a = render_stutter_rates(0.0, 0.0, -7.0);
        let b = render_stutter_rates(0.0, 7.0, 4.0);
        assert!(a.iter().zip(b).all(|(x, y)| x.to_bits() == y.to_bits()));
    }

    #[test]
    fn mid_block_note_with_delay_is_deterministic() {
        // Guard the single full-buffer bus path with a mid-block note-on (the
        // shape that used to pair segment bus + full-buffer bus).
        let params = HelmiraParams::default();
        instant_amp(&params);
        params.set_plain(6, 1.0);
        params.set_plain(9, 4.0);
        params.set_plain(10, 0.0);
        params.set_plain(14, 0.0);
        params.set_plain(17, 0.0);
        params.set_plain(165, 1.0);
        params.set_plain(166, 0.5);
        params.set_plain(167, 0.5);
        params.set_plain(168, 5.0);
        params.set_plain(169, 0.0);
        let mut state_a = Helmira::init(&params, 48_000.0);
        let mut state_b = Helmira::init(&params, 48_000.0);
        let mut notes = NoteBuffer::new();
        notes.push(NoteEvent::on(64, 1, 69, 1.0));
        let a = render_block(&mut state_a, &params, notes.clone(), 256, 48_000.0).0;
        let b = render_block(&mut state_b, &params, notes, 256, 48_000.0).0;
        assert!(a.iter().all(|s| s.is_finite()));
        assert!(a.iter().zip(b).all(|(x, y)| x.to_bits() == y.to_bits()));
        assert!(a.iter().skip(64).any(|s| s.abs() > 1e-6));
    }

    #[test]
    fn stutter_on_changes_buffer() {
        let off = render_stutter_case(0.0);
        let on = render_stutter_case(1.0);
        assert!(off.iter().zip(&on).any(|(a, b)| (a - b).abs() > 1e-6));
        assert!(on.iter().all(|sample| sample.is_finite()));
    }

    #[test]
    fn filter_route_dest_cutoff_changes_timbre() {
        let dry = HelmiraParams::default();
        dry.set_plain(142, 1.0);
        dry.set_plain(143, 80.0);
        dry.set_plain(32, 0.0);
        dry.set_plain(33, 0.0);
        dry.set_plain(34, 1.0);
        let routed = HelmiraParams::default();
        routed.set_plain(142, 1.0);
        routed.set_plain(143, 80.0);
        routed.set_plain(32, 0.0);
        routed.set_plain(33, 0.0);
        routed.set_plain(34, 1.0);
        routed.set_plain(54, 2.0);
        routed.set_plain(55, 2.0);
        routed.set_plain(56, 1.0);
        let dry = render_filter_case(&dry);
        let routed = render_filter_case(&routed);
        assert!(dry.iter().zip(routed).any(|(a, b)| (a - b).abs() > 1e-6));
    }

    #[test]
    fn fil_env_depth_moves_cutoff_when_filter_on() {
        let shallow = HelmiraParams::default();
        shallow.set_plain(142, 1.0);
        shallow.set_plain(143, 80.0);
        shallow.set_plain(32, 0.0);
        shallow.set_plain(33, 0.0);
        shallow.set_plain(34, 1.0);
        let deep = HelmiraParams::default();
        deep.set_plain(142, 1.0);
        deep.set_plain(143, 80.0);
        deep.set_plain(32, 0.0);
        deep.set_plain(33, 0.0);
        deep.set_plain(34, 1.0);
        deep.set_plain(36, 48.0);
        let shallow = render_filter_case(&shallow);
        let deep = render_filter_case(&deep);
        assert!(shallow.iter().zip(deep).any(|(a, b)| (a - b).abs() > 1e-6));
    }

    #[test]
    fn mod_fil_envs_do_not_change_mix_at_defaults() {
        fn render(params: &HelmiraParams) -> Vec<f32> {
            instant_amp(params);
            params.set_plain(10, 0.0);
            let mut state = Helmira::init(params, 48_000.0);
            let mut notes = NoteBuffer::new();
            notes.push(NoteEvent::on(0, 1, 69, 1.0));
            render_block(&mut state, params, notes, 128, 48_000.0).0
        }

        let defaults = HelmiraParams::default();
        let extreme = HelmiraParams::default();
        extreme.set_plain(28, 4.0);
        extreme.set_plain(29, 0.0);
        extreme.set_plain(30, 0.0);
        extreme.set_plain(31, 4.0);
        extreme.set_plain(32, 4.0);
        extreme.set_plain(33, 0.0);
        extreme.set_plain(34, 1.0);
        extreme.set_plain(35, 4.0);

        let baseline = render(&defaults);
        let changed_envelopes = render(&extreme);
        assert!(
            baseline
                .iter()
                .zip(changed_envelopes)
                .all(|(a, b)| (a - b).abs() < 1e-6)
        );
    }

    #[test]
    fn voice_ends_on_amp_not_mod_env() {
        let params = HelmiraParams::default();
        instant_amp(&params);
        params.set_plain(31, 4.0);
        params.set_plain(35, 4.0);
        let mut state = Helmira::init(&params, 48_000.0);
        let mut on = NoteBuffer::new();
        on.push(NoteEvent::on(0, 1, 69, 1.0));
        let _ = render_block(&mut state, &params, on, 8, 48_000.0);

        let mut off = NoteBuffer::new();
        off.push(NoteEvent::off(0, 1, 69, 0.0));
        let (audio, _, notes_out) = render_block(&mut state, &params, off, 8, 48_000.0);
        assert!(audio.iter().all(|sample| sample.abs() < 1e-6));
        assert!(
            notes_out
                .iter()
                .any(|event| event.kind == NoteEventKind::End)
        );
    }

    #[test]
    fn sub_only_is_audible_and_mono() {
        let params = HelmiraParams::default();
        instant_amp(&params);
        mute_main_oscs(&params);
        params.set_plain(14, 0.7);
        let mut state = Helmira::init(&params, 48_000.0);
        let mut notes = NoteBuffer::new();
        notes.push(NoteEvent::on(0, 1, 69, 1.0));
        let (left, right, _) = render_block(&mut state, &params, notes, 64, 48_000.0);
        assert!(left.iter().zip(&right).all(|(l, r)| l == r));
        assert!(left.iter().chain(&right).all(|sample| sample.is_finite()));
        assert!(left.iter().any(|sample| sample.abs() > 1e-6));
    }

    #[test]
    fn noise_only_is_audible_and_mono() {
        let params = HelmiraParams::default();
        instant_amp(&params);
        mute_main_oscs(&params);
        params.set_plain(17, 1.0);
        let mut state = Helmira::init(&params, 48_000.0);
        let mut notes = NoteBuffer::new();
        notes.push(NoteEvent::on(0, 1, 69, 1.0));
        let (left, right, _) = render_block(&mut state, &params, notes, 64, 48_000.0);
        assert!(left.iter().zip(&right).all(|(l, r)| l == r));
        assert!(left.iter().chain(&right).all(|sample| sample.is_finite()));
        assert!(left.iter().any(|sample| sample.abs() > 1e-6));
    }

    fn mute_main_oscs(params: &HelmiraParams) {
        params.set_plain(6, 0.0);
        params.set_plain(10, 0.0);
    }

    #[test]
    fn sub_octave_switch_changes_pitch() {
        let two_octaves_params = HelmiraParams::default();
        instant_amp(&two_octaves_params);
        mute_main_oscs(&two_octaves_params);
        two_octaves_params.set_plain(14, 0.7);
        two_octaves_params.set_plain(15, 0.0);
        two_octaves_params.set_plain(16, 0.0);
        let mut two_octaves_state = Helmira::init(&two_octaves_params, 48_000.0);
        let mut two_octaves_note = NoteBuffer::new();
        two_octaves_note.push(NoteEvent::on(0, 1, 60, 1.0));
        let (two_octaves, _, _) = render_block(
            &mut two_octaves_state,
            &two_octaves_params,
            two_octaves_note,
            64,
            48_000.0,
        );

        let three_octaves_params = HelmiraParams::default();
        instant_amp(&three_octaves_params);
        mute_main_oscs(&three_octaves_params);
        three_octaves_params.set_plain(14, 0.7);
        three_octaves_params.set_plain(15, 0.0);
        three_octaves_params.set_plain(16, 1.0);
        let mut three_octaves_state = Helmira::init(&three_octaves_params, 48_000.0);
        let mut three_octaves_note = NoteBuffer::new();
        three_octaves_note.push(NoteEvent::on(0, 1, 60, 1.0));
        let (three_octaves, _, _) = render_block(
            &mut three_octaves_state,
            &three_octaves_params,
            three_octaves_note,
            64,
            48_000.0,
        );
        assert!(
            two_octaves
                .iter()
                .chain(&three_octaves)
                .all(|sample| sample.is_finite())
        );
        assert!(
            two_octaves
                .iter()
                .zip(&three_octaves)
                .any(|(a, b)| (a - b).abs() > 1e-6)
        );
    }

    #[test]
    fn sub_shuffle_on_square_changes_output() {
        // Square sub + shuffle → Pulse + duty; must differ from unshuffled square.
        let plain = HelmiraParams::default();
        instant_amp(&plain);
        mute_main_oscs(&plain);
        plain.set_plain(14, 0.8);
        plain.set_plain(15, 2.0); // square
        plain.set_plain(185, 0.0);
        let mut plain_state = Helmira::init(&plain, 48_000.0);
        let mut plain_notes = NoteBuffer::new();
        plain_notes.push(NoteEvent::on(0, 1, 60, 1.0));
        let (a, _, _) = render_block(&mut plain_state, &plain, plain_notes, 96, 48_000.0);

        let shuf = HelmiraParams::default();
        instant_amp(&shuf);
        mute_main_oscs(&shuf);
        shuf.set_plain(14, 0.8);
        shuf.set_plain(15, 2.0);
        shuf.set_plain(185, 0.85);
        let mut shuf_state = Helmira::init(&shuf, 48_000.0);
        let mut shuf_notes = NoteBuffer::new();
        shuf_notes.push(NoteEvent::on(0, 1, 60, 1.0));
        let (b, _, _) = render_block(&mut shuf_state, &shuf, shuf_notes, 96, 48_000.0);

        assert!(a.iter().chain(&b).all(|s| s.is_finite()));
        assert!(a.iter().zip(&b).any(|(x, y)| (x - y).abs() > 1e-5));
    }

    #[test]
    fn sub_waveform_sine_differs_from_square() {
        let sine_params = HelmiraParams::default();
        instant_amp(&sine_params);
        mute_main_oscs(&sine_params);
        sine_params.set_plain(14, 0.7);
        sine_params.set_plain(15, 0.0);
        let mut sine_state = Helmira::init(&sine_params, 48_000.0);
        let mut sine_note = NoteBuffer::new();
        sine_note.push(NoteEvent::on(0, 1, 60, 1.0));
        let (sine, _, _) = render_block(&mut sine_state, &sine_params, sine_note, 64, 48_000.0);

        let square_params = HelmiraParams::default();
        instant_amp(&square_params);
        mute_main_oscs(&square_params);
        square_params.set_plain(14, 0.7);
        square_params.set_plain(15, 2.0);
        let mut square_state = Helmira::init(&square_params, 48_000.0);
        let mut square_note = NoteBuffer::new();
        square_note.push(NoteEvent::on(0, 1, 60, 1.0));
        let (square, _, _) =
            render_block(&mut square_state, &square_params, square_note, 64, 48_000.0);
        assert!(sine.iter().chain(&square).all(|sample| sample.is_finite()));
        assert!(sine.iter().zip(&square).any(|(a, b)| (a - b).abs() > 1e-6));
    }

    #[test]
    fn sub_waveform_digital_index_stays_finite() {
        let params = HelmiraParams::default();
        instant_amp(&params);
        mute_main_oscs(&params);
        params.set_plain(14, 0.7);
        params.set_plain(15, 7.0);
        let mut state = Helmira::init(&params, 48_000.0);
        let mut notes = NoteBuffer::new();
        notes.push(NoteEvent::on(0, 1, 69, 1.0));
        let (audio, _, _) = render_block(&mut state, &params, notes, 32, 48_000.0);
        assert!(audio.iter().all(|sample| sample.is_finite()));
        assert!(audio.iter().map(|sample| sample.abs()).sum::<f32>() > 1e-6);
    }

    #[test]
    fn sub_follows_clap_tuning_expression() {
        let params = HelmiraParams::default();
        instant_amp(&params);
        mute_main_oscs(&params);
        params.set_plain(14, 0.7);
        params.set_plain(15, 0.0);
        let mut tuned_state = Helmira::init(&params, 48_000.0);
        let mut tuned_notes = NoteBuffer::new();
        tuned_notes.push(NoteEvent::on(0, 1, 60, 1.0));
        tuned_notes.push(NoteEvent {
            sample_offset: 0,
            note_id: 1,
            port_index: 0,
            channel: 0,
            key: 60,
            kind: NoteEventKind::Expression {
                id: NoteExpression::Tuning,
                value: 12.0,
            },
        });
        let (tuned, _, _) = render_block(&mut tuned_state, &params, tuned_notes, 64, 48_000.0);

        let mut base_state = Helmira::init(&params, 48_000.0);
        let mut base_notes = NoteBuffer::new();
        base_notes.push(NoteEvent::on(0, 1, 60, 1.0));
        let (base, _, _) = render_block(&mut base_state, &params, base_notes, 64, 48_000.0);
        assert!(tuned.iter().chain(&base).all(|sample| sample.is_finite()));
        assert!(tuned.iter().zip(&base).any(|(a, b)| (a - b).abs() > 1e-6));
    }

    #[test]
    fn noise_ignores_midi_key() {
        let params = HelmiraParams::default();
        instant_amp(&params);
        mute_main_oscs(&params);
        params.set_plain(17, 1.0);
        let mut low_state = Helmira::init(&params, 48_000.0);
        let mut low_notes = NoteBuffer::new();
        low_notes.push(NoteEvent::on(0, 1, 48, 1.0));
        let (low, _, _) = render_block(&mut low_state, &params, low_notes, 64, 48_000.0);

        let mut high_state = Helmira::init(&params, 48_000.0);
        let mut high_notes = NoteBuffer::new();
        high_notes.push(NoteEvent::on(0, 1, 72, 1.0));
        let (high, _, _) = render_block(&mut high_state, &params, high_notes, 64, 48_000.0);
        assert_eq!(low, high);
    }

    #[test]
    fn osc2_muted_matches_osc1_only_energy() {
        let one_params = HelmiraParams::default();
        instant_amp(&one_params);
        one_params.set_plain(10, 0.0);
        let mut one_state = Helmira::init(&one_params, 48_000.0);
        let mut one_note = NoteBuffer::new();
        one_note.push(NoteEvent::on(0, 1, 69, 1.0));
        let (one, _, _) = render_block(&mut one_state, &one_params, one_note, 64, 48_000.0);
        assert!(one.iter().any(|sample| sample.abs() > 1e-6));

        let two_params = HelmiraParams::default();
        instant_amp(&two_params);
        let mut two_state = Helmira::init(&two_params, 48_000.0);
        let mut two_note = NoteBuffer::new();
        two_note.push(NoteEvent::on(0, 1, 69, 1.0));
        let (two, _, _) = render_block(&mut two_state, &two_params, two_note, 64, 48_000.0);
        assert!(
            two.iter()
                .any(|sample| sample.abs() > one.iter().map(|s| s.abs()).fold(0.0, f32::max))
        );
    }

    #[test]
    fn cross_mod_changes_osc1_when_osc2_muted() {
        let render = |amount: f64| {
            let params = HelmiraParams::default();
            instant_amp(&params);
            params.set_plain(1, 1.0);
            params.set_plain(10, 0.0);
            params.set_plain(9, 0.0);
            params.set_plain(13, 0.0);
            params.set_plain(11, 7.0);
            params.set_plain(18, amount);
            let mut state = Helmira::init(&params, 48_000.0);
            let mut notes = NoteBuffer::new();
            notes.push(NoteEvent::on(0, 1, 60, 1.0));
            render_block(&mut state, &params, notes, 256, 48_000.0).0
        };

        let unmodulated = render(0.0);
        let modulated = render(0.5);
        assert!(
            unmodulated
                .iter()
                .chain(&modulated)
                .all(|sample| sample.is_finite())
        );
        assert!(
            unmodulated
                .iter()
                .zip(&modulated)
                .any(|(a, b)| (a - b).abs() > 1e-6)
        );
    }

    #[test]
    fn cross_mod_changes_supersaw_side_voices() {
        let render = |amount: f64| {
            let params = HelmiraParams::default();
            instant_amp(&params);
            params.set_plain(1, 1.0);
            params.set_plain(9, 11.0);
            params.set_plain(10, 0.0);
            params.set_plain(11, 7.0);
            params.set_plain(18, amount);
            params.set_plain(23, 60.0);
            params.set_plain(187, 1.0);
            let mut state = Helmira::init(&params, 48_000.0);
            let mut notes = NoteBuffer::new();
            notes.push(NoteEvent::on(0, 1, 60, 1.0));
            render_block(&mut state, &params, notes, 1024, 48_000.0).0
        };
        let dry = render(0.0);
        let modulated = render(0.5);
        assert!(dry.iter().chain(&modulated).all(|s| s.is_finite()));
        assert!(
            dry.iter()
                .zip(&modulated)
                .any(|(a, b)| (a - b).abs() > 1e-5)
        );
    }

    #[test]
    fn cross_mod_reaches_wide_unison_side_through_stereo_filters() {
        let render = |wave, engine, style, amount| {
            let params = HelmiraParams::default();
            instant_amp(&params);
            for (id, value) in [
                (6, 1.0),
                (9, wave),
                (10, 0.0),
                (11, 7.0),
                (18, amount),
                (22, 3.0),
                (23, 40.0),
                (175, 1.0),
                (187, 1.0),
                (142, 1.0),
                (143, 112.0),
                (144, 0.3),
                (148, style),
                (207, engine),
                (150, 0.0),
                (158, 0.0),
                (161, 0.0),
                (165, 0.0),
                (171, 0.0),
            ] {
                params.set_plain(id, value);
            }
            let mut state = Helmira::init(&params, 48_000.0);
            let mut notes = NoteBuffer::new();
            notes.push(NoteEvent::on(0, 1, 60, 1.0));
            let (left, right, _) = render_block(&mut state, &params, notes, 4096, 48_000.0);
            (left, right)
        };
        for wave in [1.0, 4.0, 11.0] {
            for (engine, style) in [(0.0, 0.0), (0.0, 1.0), (1.0, 1.0)] {
                let dry = render(wave, engine, style, 0.0);
                let wet = render(wave, engine, style, 0.5);
                let mut side_energy = 0.0;
                let mut difference = 0.0;
                for index in 1024..4096 {
                    let a = (dry.0[index] - dry.1[index]) * 0.5;
                    let b = (wet.0[index] - wet.1[index]) * 0.5;
                    assert!(a.is_finite() && b.is_finite());
                    side_energy += a * a;
                    difference += (a - b).powi(2);
                }
                assert!(side_energy > 1e-5, "stereo side missing for wave {wave}");
                let relative_difference = (difference / side_energy).sqrt();
                eprintln!(
                    "B13 wave={wave} engine={engine} style={style}: side difference={relative_difference:.4}"
                );
                assert!(
                    relative_difference > 0.01,
                    "cross-mod must reach the side voices"
                );
            }
        }
    }

    #[test]
    fn muted_osc2_transpose_still_modulates_osc1() {
        let render = |transpose: f64| {
            let params = HelmiraParams::default();
            instant_amp(&params);
            params.set_plain(1, 1.0);
            params.set_plain(10, 0.0);
            params.set_plain(9, 0.0);
            params.set_plain(13, 0.0);
            params.set_plain(11, transpose);
            params.set_plain(18, 0.5);
            let mut state = Helmira::init(&params, 48_000.0);
            let mut notes = NoteBuffer::new();
            notes.push(NoteEvent::on(0, 1, 60, 1.0));
            render_block(&mut state, &params, notes, 256, 48_000.0).0
        };

        let unison = render(0.0);
        let fifth = render(7.0);
        assert!(unison.iter().chain(&fifth).all(|sample| sample.is_finite()));
        assert!(unison.iter().zip(&fifth).any(|(a, b)| (a - b).abs() > 1e-6));
    }

    #[test]
    fn cross_mod_zero_matches_unmodulated() {
        let render = |set_zero: bool| {
            let params = HelmiraParams::default();
            instant_amp(&params);
            if set_zero {
                params.set_plain(18, 0.0);
            }
            let mut state = Helmira::init(&params, 48_000.0);
            let mut notes = NoteBuffer::new();
            notes.push(NoteEvent::on(0, 1, 69, 1.0));
            render_block(&mut state, &params, notes, 64, 48_000.0).0
        };

        assert_eq!(render(false), render(true));
    }

    #[test]
    fn cross_mod_stays_finite_at_max() {
        let params = HelmiraParams::default();
        instant_amp(&params);
        params.set_plain(18, 0.5);
        let mut state = Helmira::init(&params, 48_000.0);
        let mut notes = NoteBuffer::new();
        notes.push(NoteEvent::on(0, 1, 69, 1.0));
        let (left, right, _) = render_block(&mut state, &params, notes, 64, 48_000.0);
        assert!(left.iter().chain(&right).all(|sample| sample.is_finite()));
    }

    #[test]
    fn feedback_zero_matches_dry() {
        let render = |set_zero: bool| {
            let params = HelmiraParams::default();
            instant_amp(&params);
            if set_zero {
                params.set_plain(19, 0.0);
            }
            let mut state = Helmira::init(&params, 48_000.0);
            let mut notes = NoteBuffer::new();
            notes.push(NoteEvent::on(0, 1, 69, 1.0));
            render_block(&mut state, &params, notes, 64, 48_000.0).0
        };

        assert_eq!(render(false), render(true));
    }

    #[test]
    fn feedback_amount_changes_mix() {
        let render = |amount: f64| {
            let params = HelmiraParams::default();
            instant_amp(&params);
            params.set_plain(1, 1.0);
            params.set_plain(9, 0.0);
            params.set_plain(13, 0.0);
            params.set_plain(19, amount);
            let mut state = Helmira::init(&params, 48_000.0);
            let mut notes = NoteBuffer::new();
            notes.push(NoteEvent::on(0, 1, 69, 1.0));
            render_block(&mut state, &params, notes, 256, 48_000.0).0
        };

        let dry = render(0.0);
        let feedback = render(0.5);
        assert!(dry.iter().chain(&feedback).all(|sample| sample.is_finite()));
        assert!(dry.iter().zip(&feedback).any(|(a, b)| (a - b).abs() > 1e-6));
    }

    #[test]
    fn feedback_transpose_octave_changes_comb() {
        let render = |transpose: f64| {
            let params = HelmiraParams::default();
            instant_amp(&params);
            params.set_plain(1, 1.0);
            params.set_plain(9, 0.0);
            params.set_plain(13, 0.0);
            params.set_plain(19, 0.5);
            params.set_plain(20, transpose);
            let mut state = Helmira::init(&params, 48_000.0);
            let mut notes = NoteBuffer::new();
            notes.push(NoteEvent::on(0, 1, 60, 1.0));
            render_block(&mut state, &params, notes, 256, 48_000.0).0
        };

        let base = render(0.0);
        let octave = render(12.0);
        assert!(base.iter().chain(&octave).all(|sample| sample.is_finite()));
        assert!(base.iter().zip(&octave).any(|(a, b)| (a - b).abs() > 1e-6));
    }

    #[test]
    fn feedback_negative_amount_differs_from_positive() {
        let render = |amount: f64| {
            let params = HelmiraParams::default();
            instant_amp(&params);
            params.set_plain(1, 1.0);
            params.set_plain(9, 0.0);
            params.set_plain(13, 0.0);
            params.set_plain(19, amount);
            let mut state = Helmira::init(&params, 48_000.0);
            let mut notes = NoteBuffer::new();
            notes.push(NoteEvent::on(0, 1, 69, 1.0));
            render_block(&mut state, &params, notes, 256, 48_000.0).0
        };

        let positive = render(0.5);
        let negative = render(-0.5);
        assert!(
            positive
                .iter()
                .chain(&negative)
                .all(|sample| sample.is_finite())
        );
        assert!(
            positive
                .iter()
                .zip(&negative)
                .any(|(a, b)| (a - b).abs() > 1e-6)
        );
    }

    #[test]
    fn feedback_stays_finite_at_plus_minus_one() {
        let render = |amount: f64| {
            let params = HelmiraParams::default();
            instant_amp(&params);
            params.set_plain(1, 1.0);
            params.set_plain(9, 0.0);
            params.set_plain(13, 0.0);
            params.set_plain(19, amount);
            let mut state = Helmira::init(&params, 48_000.0);
            let mut notes = NoteBuffer::new();
            notes.push(NoteEvent::on(0, 1, 69, 1.0));
            render_block(&mut state, &params, notes, 512, 48_000.0).0
        };
        let dry = render(0.0);

        for amount in [1.0, -1.0] {
            let feedback = render(amount);
            assert!(feedback.iter().all(|sample| sample.is_finite()));
            assert!(dry.iter().zip(&feedback).any(|(a, b)| (a - b).abs() > 1e-6));
        }
    }

    #[test]
    fn unison_voices_one_matches_dry() {
        let render = |explicit_one: bool| {
            let params = HelmiraParams::default();
            instant_amp(&params);
            params.set_plain(9, 0.0);
            params.set_plain(13, 0.0);
            if explicit_one {
                params.set_plain(22, 1.0);
                params.set_plain(25, 1.0);
            }
            let mut state = Helmira::init(&params, 48_000.0);
            let mut notes = NoteBuffer::new();
            notes.push(NoteEvent::on(0, 1, 69, 1.0));
            render_block(&mut state, &params, notes, 64, 48_000.0).0
        };

        assert_eq!(render(false), render(true));
    }

    #[test]
    fn unison_three_voices_changes_osc1() {
        let render = |voices: f64| {
            let params = HelmiraParams::default();
            instant_amp(&params);
            params.set_plain(1, 1.0);
            params.set_plain(10, 0.0);
            params.set_plain(9, 0.0);
            params.set_plain(13, 0.0);
            params.set_plain(23, 0.0);
            params.set_plain(22, voices);
            let mut state = Helmira::init(&params, 48_000.0);
            let mut notes = NoteBuffer::new();
            notes.push(NoteEvent::on(0, 1, 69, 1.0));
            render_block(&mut state, &params, notes, 256, 48_000.0).0
        };

        let one = render(1.0);
        let three = render(3.0);
        assert!(one.iter().chain(&three).all(|sample| sample.is_finite()));
        assert!(one.iter().zip(&three).any(|(a, b)| (a - b).abs() > 1e-6));
    }

    #[test]
    fn unison_detune_changes_beating() {
        let render = |detune: f64| {
            let params = HelmiraParams::default();
            instant_amp(&params);
            params.set_plain(10, 0.0);
            params.set_plain(9, 0.0);
            params.set_plain(13, 0.0);
            params.set_plain(22, 5.0);
            params.set_plain(23, detune);
            let mut state = Helmira::init(&params, 48_000.0);
            let mut notes = NoteBuffer::new();
            notes.push(NoteEvent::on(0, 1, 60, 1.0));
            render_block(&mut state, &params, notes, 256, 48_000.0).0
        };

        let centered = render(0.0);
        let detuned = render(100.0);
        assert!(
            centered
                .iter()
                .chain(&detuned)
                .all(|sample| sample.is_finite())
        );
        assert!(
            centered
                .iter()
                .zip(&detuned)
                .any(|(a, b)| (a - b).abs() > 1e-6)
        );
    }

    #[test]
    fn unison_harmonize_changes_osc1() {
        let render = |harmonize: f64| {
            let params = HelmiraParams::default();
            instant_amp(&params);
            params.set_plain(10, 0.0);
            params.set_plain(9, 0.0);
            params.set_plain(13, 0.0);
            params.set_plain(22, 5.0);
            params.set_plain(23, 10.0);
            params.set_plain(24, harmonize);
            let mut state = Helmira::init(&params, 48_000.0);
            let mut notes = NoteBuffer::new();
            notes.push(NoteEvent::on(0, 1, 60, 1.0));
            render_block(&mut state, &params, notes, 256, 48_000.0).0
        };

        let detuned = render(0.0);
        let harmonized = render(1.0);
        assert!(
            detuned
                .iter()
                .chain(&harmonized)
                .all(|sample| sample.is_finite())
        );
        assert!(
            detuned
                .iter()
                .zip(&harmonized)
                .any(|(a, b)| (a - b).abs() > 1e-6)
        );
    }

    #[test]
    fn unison_osc1_harmonize_high_note_drops_invalid_extras() {
        let render = |prime_with_low_note: bool| {
            let params = HelmiraParams::default();
            instant_amp(&params);
            params.set_plain(1, 1.0);
            params.set_plain(10, 0.0);
            params.set_plain(9, 0.0);
            params.set_plain(13, 0.0);
            params.set_plain(22, 15.0);
            params.set_plain(23, 0.0);
            params.set_plain(24, 1.0);
            let mut state = Helmira::init(&params, 48_000.0);
            if prime_with_low_note {
                let mut low = NoteBuffer::new();
                low.push(NoteEvent::on(0, 1, 60, 1.0));
                render_block(&mut state, &params, low, 256, 48_000.0);
            }
            let mut high = NoteBuffer::new();
            high.push(NoteEvent::on(0, 1, 93, 1.0));
            render_block(&mut state, &params, high, 256, 48_000.0).0
        };

        let fresh = render(false);
        let retriggered = render(true);
        assert!(
            fresh
                .iter()
                .chain(&retriggered)
                .all(|sample| sample.is_finite())
        );
        assert!(
            fresh
                .iter()
                .zip(&retriggered)
                .all(|(a, b)| (a - b).abs() < 1e-6)
        );
    }

    #[test]
    fn unison_osc2_harmonize_high_note_drops_invalid_extras() {
        let render = |prime_with_low_note: bool| {
            let params = HelmiraParams::default();
            instant_amp(&params);
            params.set_plain(1, 1.0);
            params.set_plain(6, 0.0);
            params.set_plain(9, 0.0);
            params.set_plain(13, 0.0);
            params.set_plain(25, 15.0);
            params.set_plain(26, 0.0);
            params.set_plain(27, 1.0);
            let mut state = Helmira::init(&params, 48_000.0);
            if prime_with_low_note {
                let mut low = NoteBuffer::new();
                low.push(NoteEvent::on(0, 1, 60, 1.0));
                render_block(&mut state, &params, low, 256, 48_000.0);
            }
            let mut high = NoteBuffer::new();
            high.push(NoteEvent::on(0, 1, 93, 1.0));
            render_block(&mut state, &params, high, 256, 48_000.0).0
        };

        let fresh = render(false);
        let retriggered = render(true);
        assert!(
            fresh
                .iter()
                .chain(&retriggered)
                .all(|sample| sample.is_finite())
        );
        assert!(
            fresh
                .iter()
                .zip(&retriggered)
                .all(|(a, b)| (a - b).abs() < 1e-6)
        );
    }

    #[test]
    fn unison_osc2_voices_change_when_osc1_muted() {
        let render = |voices: f64| {
            let params = HelmiraParams::default();
            instant_amp(&params);
            params.set_plain(6, 0.0);
            params.set_plain(9, 0.0);
            params.set_plain(13, 0.0);
            params.set_plain(26, 0.0);
            params.set_plain(25, voices);
            let mut state = Helmira::init(&params, 48_000.0);
            let mut notes = NoteBuffer::new();
            notes.push(NoteEvent::on(0, 1, 69, 1.0));
            render_block(&mut state, &params, notes, 256, 48_000.0).0
        };

        let one = render(1.0);
        let seven = render(7.0);
        assert!(one.iter().chain(&seven).all(|sample| sample.is_finite()));
        assert!(one.iter().zip(&seven).any(|(a, b)| (a - b).abs() > 1e-6));
    }

    #[test]
    fn unison_stays_finite_at_max() {
        let params = HelmiraParams::default();
        instant_amp(&params);
        params.set_plain(9, 0.0);
        params.set_plain(13, 0.0);
        params.set_plain(22, 15.0);
        params.set_plain(23, 100.0);
        params.set_plain(24, 1.0);
        params.set_plain(25, 15.0);
        params.set_plain(26, 100.0);
        params.set_plain(27, 1.0);
        let mut state = Helmira::init(&params, 48_000.0);
        let mut notes = NoteBuffer::new();
        notes.push(NoteEvent::on(0, 1, 69, 1.0));
        let (left, right, _) = render_block(&mut state, &params, notes, 64, 48_000.0);
        assert!(left.iter().chain(&right).all(|sample| sample.is_finite()));
    }

    #[test]
    fn osc2_muted_left_equals_right() {
        let params = HelmiraParams::default();
        instant_amp(&params);
        params.set_plain(10, 0.0);
        let mut state = Helmira::init(&params, 48_000.0);
        let mut notes = NoteBuffer::new();
        notes.push(NoteEvent::on(0, 1, 69, 1.0));
        let (left, right, _) = render_block(&mut state, &params, notes, 32, 48_000.0);
        assert!(left.iter().zip(&right).all(|(l, r)| l == r));
        assert!(left.iter().chain(&right).all(|sample| sample.is_finite()));
    }

    #[test]
    fn osc2_transpose_octave_up_differs() {
        let transposed_params = HelmiraParams::default();
        instant_amp(&transposed_params);
        transposed_params.set_plain(6, 0.0);
        transposed_params.set_plain(11, 12.0);
        let mut transposed_state = Helmira::init(&transposed_params, 48_000.0);
        let mut transposed_note = NoteBuffer::new();
        transposed_note.push(NoteEvent::on(0, 1, 60, 1.0));
        let (transposed, _, _) = render_block(
            &mut transposed_state,
            &transposed_params,
            transposed_note,
            64,
            48_000.0,
        );

        let base_params = HelmiraParams::default();
        instant_amp(&base_params);
        base_params.set_plain(6, 0.0);
        let mut base_state = Helmira::init(&base_params, 48_000.0);
        let mut base_note = NoteBuffer::new();
        base_note.push(NoteEvent::on(0, 1, 60, 1.0));
        let (base, _, _) = render_block(&mut base_state, &base_params, base_note, 64, 48_000.0);
        assert!(
            transposed
                .iter()
                .chain(&base)
                .all(|sample| sample.is_finite())
        );
        assert!(
            transposed
                .iter()
                .zip(&base)
                .any(|(a, b)| (a - b).abs() > 1e-6)
        );
    }

    #[test]
    fn osc1_tune_one_semitone_differs() {
        let tuned_params = HelmiraParams::default();
        instant_amp(&tuned_params);
        tuned_params.set_plain(10, 0.0);
        tuned_params.set_plain(8, 1.0);
        let mut tuned_state = Helmira::init(&tuned_params, 48_000.0);
        let mut tuned_note = NoteBuffer::new();
        tuned_note.push(NoteEvent::on(0, 1, 60, 1.0));
        let (tuned, _, _) = render_block(&mut tuned_state, &tuned_params, tuned_note, 64, 48_000.0);

        let base_params = HelmiraParams::default();
        instant_amp(&base_params);
        base_params.set_plain(10, 0.0);
        let mut base_state = Helmira::init(&base_params, 48_000.0);
        let mut base_note = NoteBuffer::new();
        base_note.push(NoteEvent::on(0, 1, 60, 1.0));
        let (base, _, _) = render_block(&mut base_state, &base_params, base_note, 64, 48_000.0);
        assert!(tuned.iter().chain(&base).all(|sample| sample.is_finite()));
        assert!(tuned.iter().zip(&base).any(|(a, b)| (a - b).abs() > 1e-6));
    }

    #[test]
    fn osc_waveform_sine_differs_from_saw() {
        let sine_params = HelmiraParams::default();
        instant_amp(&sine_params);
        sine_params.set_plain(10, 0.0);
        sine_params.set_plain(9, 0.0);
        let mut sine_state = Helmira::init(&sine_params, 48_000.0);
        let mut sine_note = NoteBuffer::new();
        sine_note.push(NoteEvent::on(0, 1, 60, 1.0));
        let (sine, _, _) = render_block(&mut sine_state, &sine_params, sine_note, 64, 48_000.0);

        let saw_params = HelmiraParams::default();
        instant_amp(&saw_params);
        saw_params.set_plain(10, 0.0);
        saw_params.set_plain(9, 4.0);
        let mut saw_state = Helmira::init(&saw_params, 48_000.0);
        let mut saw_note = NoteBuffer::new();
        saw_note.push(NoteEvent::on(0, 1, 60, 1.0));
        let (saw, _, _) = render_block(&mut saw_state, &saw_params, saw_note, 64, 48_000.0);
        assert!(sine.iter().zip(&saw).any(|(a, b)| (a - b).abs() > 1e-6));
    }

    #[test]
    fn osc_waveform_digital_index_stays_finite() {
        let digital_params = HelmiraParams::default();
        instant_amp(&digital_params);
        digital_params.set_plain(9, 7.0);
        digital_params.set_plain(13, 10.0);
        let mut digital_state = Helmira::init(&digital_params, 48_000.0);
        let mut digital_note = NoteBuffer::new();
        digital_note.push(NoteEvent::on(0, 1, 69, 1.0));
        let (digital, _, _) = render_block(
            &mut digital_state,
            &digital_params,
            digital_note,
            32,
            48_000.0,
        );

        let saw_params = HelmiraParams::default();
        instant_amp(&saw_params);
        saw_params.set_plain(9, 4.0);
        saw_params.set_plain(13, 4.0);
        let mut saw_state = Helmira::init(&saw_params, 48_000.0);
        let mut saw_note = NoteBuffer::new();
        saw_note.push(NoteEvent::on(0, 1, 69, 1.0));
        let (saw, _, _) = render_block(&mut saw_state, &saw_params, saw_note, 32, 48_000.0);
        assert!(digital.iter().all(|sample| sample.is_finite()));
        assert!(digital.iter().map(|sample| sample.abs()).sum::<f32>() > 1e-6);
        assert!(digital.iter().zip(&saw).any(|(a, b)| (a - b).abs() > 1e-6));
    }

    #[test]
    fn supersaw_mix_changes_seven_voice_render() {
        let render = |mix: f64| {
            let params = HelmiraParams::default();
            instant_amp(&params);
            params.set_plain(9, 11.0);
            params.set_plain(10, 0.0);
            params.set_plain(23, 60.0);
            params.set_plain(187, mix);
            let mut state = Helmira::init(&params, 48_000.0);
            let mut notes = NoteBuffer::new();
            notes.push(NoteEvent::on(0, 1, 60, 1.0));
            render_block(&mut state, &params, notes, 1024, 48_000.0).0
        };
        let center = render(0.0);
        let sides = render(1.0);
        assert!(center.iter().all(|sample| sample.is_finite()));
        assert!(sides.iter().all(|sample| sample.is_finite()));
        assert!(center.iter().zip(&sides).any(|(a, b)| (a - b).abs() > 1e-5));
    }

    #[test]
    fn first_voice_params_match_helm_amp_defaults() {
        let params = HelmiraParams::default();
        assert_eq!(params.get_plain(1), Some(0.8));
        assert_eq!(params.get_plain(2), Some(0.011999957025));
        assert_eq!(params.get_plain(3), Some(2.25));
        assert_eq!(params.get_plain(4), Some(1.0));
        assert_eq!(params.get_plain(5), Some(0.09));

        let infos = params.param_infos();
        let info = |id: u32| {
            *infos
                .iter()
                .find(|info| info.id == id)
                .unwrap_or_else(|| panic!("missing param id {id}"))
        };

        assert!(info(1).name.contains("Master"));
        assert_eq!(info(1).range.min(), 0.0);
        assert_eq!(info(1).range.max(), 1.0);

        assert_eq!(info(2).name, "Amp Attack");
        assert_eq!(info(2).range.min(), 0.0);
        assert_eq!(info(2).range.max(), 16.0);
        assert_eq!(info(2).unit, ParamUnit::Seconds);
        assert_eq!(info(2).range.denormalize(0.5), 4.0);
        assert_eq!(info(2).range.normalize(4.0), 0.5);
        assert_eq!(info(2).range.denormalize(0.0), 0.0);

        assert_eq!(info(3).name, "Amp Decay");
        assert_eq!(info(3).range.min(), 0.0);
        assert_eq!(info(3).range.max(), 16.0);
        assert_eq!(info(3).unit, ParamUnit::Seconds);

        assert_eq!(info(4).name, "Amp Sustain");
        assert_eq!(info(4).range.min(), 0.0);
        assert_eq!(info(4).range.max(), 1.0);

        assert_eq!(info(5).name, "Amp Release");
        assert_eq!(info(5).range.min(), 0.0);
        assert_eq!(info(5).range.max(), 16.0);
        assert_eq!(info(5).unit, ParamUnit::Seconds);
    }

    fn instant_amp(params: &HelmiraParams) {
        params.set_plain(1, 1.0);
        params.set_plain(2, 0.0);
        params.set_plain(3, 0.0);
        params.set_plain(4, 1.0);
        params.set_plain(5, 0.0);
    }

    fn render_block(
        state: &mut <Helmira as PluginLogic>::DspState,
        params: &HelmiraParams,
        notes: NoteBuffer,
        n: usize,
        sample_rate: f64,
    ) -> (Vec<f32>, Vec<f32>, NoteBuffer) {
        render_with_midi(state, params, notes, MidiBuffer::new(), n, sample_rate)
    }

    fn render_with_midi(
        state: &mut <Helmira as PluginLogic>::DspState,
        params: &HelmiraParams,
        notes: NoteBuffer,
        midi: MidiBuffer,
        n: usize,
        sample_rate: f64,
    ) -> (Vec<f32>, Vec<f32>, NoteBuffer) {
        render_with_tuning(
            state,
            params,
            notes,
            midi,
            Tuning::disabled(),
            n,
            sample_rate,
        )
    }

    fn render_with_tuning(
        state: &mut <Helmira as PluginLogic>::DspState,
        params: &HelmiraParams,
        notes: NoteBuffer,
        midi: MidiBuffer,
        tuning: Tuning,
        n: usize,
        sample_rate: f64,
    ) -> (Vec<f32>, Vec<f32>, NoteBuffer) {
        let mut left = vec![1.0f32; n];
        let mut right = vec![1.0f32; n];
        let mut outputs = [&mut left[..], &mut right[..]];
        let mut buffer = AudioBuffer::from_slices_checked(&[], &mut outputs, n);
        let mut context = ProcessContext::new(sample_rate, n)
            .with_notes(notes)
            .with_midi(midi)
            .with_tuning(tuning);
        assert!(matches!(
            Helmira::process(state, params, &mut buffer, &mut context),
            ProcessStatus::Continue | ProcessStatus::Sleep
        ));
        (left, right, context.notes_out)
    }

    fn render_with_ump(
        state: &mut <Helmira as PluginLogic>::DspState,
        params: &HelmiraParams,
        notes: NoteBuffer,
        ump: UmpBuffer,
        n: usize,
    ) -> (Vec<f32>, Vec<f32>, NoteBuffer) {
        let mut left = vec![0.0f32; n];
        let mut right = vec![0.0f32; n];
        let mut outputs = [&mut left[..], &mut right[..]];
        let mut buffer = AudioBuffer::from_slices_checked(&[], &mut outputs, n);
        let mut context = ProcessContext::new(48_000.0, n)
            .with_notes(notes)
            .with_ump(ump);
        assert!(matches!(
            Helmira::process(state, params, &mut buffer, &mut context),
            ProcessStatus::Continue | ProcessStatus::Sleep
        ));
        (left, right, context.notes_out)
    }

    struct FixedTuning {
        offset_st: f64,
        play: bool,
    }

    impl TuningProvider for FixedTuning {
        fn relative_offset(&self, _: i32, _: i32, _: i32, _: u32) -> f64 {
            self.offset_st
        }

        fn should_play(&self, _: i32, _: i32, _: i32) -> bool {
            self.play
        }
    }

    #[test]
    fn host_tuning_relative_offset_shifts_pitch_vs_et() {
        let params = HelmiraParams::default();
        instant_amp(&params);
        params.set_plain(6, 1.0);
        params.set_plain(9, 4.0);
        params.set_plain(10, 0.0);
        let note = || {
            let mut notes = NoteBuffer::new();
            notes.push(NoteEvent::on(0, 1, 60, 1.0));
            notes
        };
        let mut equal = Helmira::init(&params, 48_000.0);
        let (equal, _, _) = render_block(&mut equal, &params, note(), 8192, 48_000.0);
        let mut tuned = Helmira::init(&params, 48_000.0);
        let (tuned, _, _) = render_with_tuning(
            &mut tuned,
            &params,
            note(),
            MidiBuffer::new(),
            Tuning::new(Arc::new(FixedTuning {
                offset_st: 12.0,
                play: true,
            })),
            8192,
            48_000.0,
        );
        let equal_zc = zero_cross_count(&equal[2048..]) as f32;
        let tuned_zc = zero_cross_count(&tuned[2048..]) as f32;
        assert!(equal_zc > 10.0);
        assert!((tuned_zc / equal_zc - 2.0).abs() < 0.15);
    }

    #[test]
    fn host_tuning_should_play_false_skips_note_on() {
        let params = HelmiraParams::default();
        instant_amp(&params);
        let mut state = Helmira::init(&params, 48_000.0);
        let mut notes = NoteBuffer::new();
        notes.push(NoteEvent::on(0, 1, 60, 1.0));
        let (left, right, _) = render_with_tuning(
            &mut state,
            &params,
            notes,
            MidiBuffer::new(),
            Tuning::new(Arc::new(FixedTuning {
                offset_st: 0.0,
                play: false,
            })),
            128,
            48_000.0,
        );
        assert!(left.iter().chain(&right).all(|sample| sample.abs() < 1e-8));
    }

    #[test]
    fn host_tuning_moves_filter_keytrack_on_noise_only() {
        let params = HelmiraParams::default();
        instant_amp(&params);
        params.set_plain(6, 0.0);
        params.set_plain(10, 0.0);
        params.set_plain(14, 0.0);
        params.set_plain(17, 1.0);
        params.set_plain(142, 1.0);
        params.set_plain(143, 60.0);
        params.set_plain(144, 0.7);
        params.set_plain(145, 1.0);
        params.set_plain(146, 0.0);
        let note = || {
            let mut notes = NoteBuffer::new();
            notes.push(NoteEvent::on(0, 1, 48, 1.0));
            notes
        };
        let mut equal = Helmira::init(&params, 48_000.0);
        let (equal, _, _) = render_block(&mut equal, &params, note(), 2048, 48_000.0);
        let mut tuned = Helmira::init(&params, 48_000.0);
        let (tuned, _, _) = render_with_tuning(
            &mut tuned,
            &params,
            note(),
            MidiBuffer::new(),
            Tuning::new(Arc::new(FixedTuning {
                offset_st: 24.0,
                play: true,
            })),
            2048,
            48_000.0,
        );
        assert!(equal.iter().any(|s| s.abs() > 1e-4));
        assert!(tuned.iter().any(|s| s.abs() > 1e-4));
        assert!(equal.iter().zip(&tuned).any(|(a, b)| (a - b).abs() > 1e-4));
    }

    #[test]
    fn host_tuning_moves_feedback_period_on_noise_only() {
        let params = HelmiraParams::default();
        instant_amp(&params);
        params.set_plain(6, 0.0);
        params.set_plain(10, 0.0);
        params.set_plain(14, 0.0);
        params.set_plain(17, 1.0);
        params.set_plain(19, 0.7);
        params.set_plain(142, 0.0);
        let note = || {
            let mut notes = NoteBuffer::new();
            notes.push(NoteEvent::on(0, 1, 48, 1.0));
            notes
        };
        let mut equal = Helmira::init(&params, 48_000.0);
        let (equal, _, _) = render_block(&mut equal, &params, note(), 2048, 48_000.0);
        let mut tuned = Helmira::init(&params, 48_000.0);
        let (tuned, _, _) = render_with_tuning(
            &mut tuned,
            &params,
            note(),
            MidiBuffer::new(),
            Tuning::new(Arc::new(FixedTuning {
                offset_st: 24.0,
                play: true,
            })),
            2048,
            48_000.0,
        );
        assert!(equal.iter().any(|s| s.abs() > 1e-4));
        assert!(tuned.iter().any(|s| s.abs() > 1e-4));
        assert!(equal.iter().zip(&tuned).any(|(a, b)| (a - b).abs() > 1e-4));
    }

    #[test]
    fn tuning_changed_bumps_generation() {
        let params = HelmiraParams::default();
        let mut state = Helmira::init(&params, 48_000.0);
        let before = state.tuning_gen;
        Helmira::tuning_changed(&mut state, &params);
        assert_eq!(state.tuning_gen, before.wrapping_add(1));
    }

    #[test]
    fn note_names_cover_full_midi_range_scientific() {
        let names = Helmira::note_names();
        assert_eq!(names.len(), 128);
        assert!(
            names
                .iter()
                .all(|entry| entry.port == 0 && entry.channel == -1)
        );
        let by_key = |key| {
            names
                .iter()
                .find(|entry| entry.key == key)
                .map(|entry| entry.name)
        };
        assert_eq!(by_key(0), Some("C-1"));
        assert_eq!(by_key(60), Some("C4"));
        assert_eq!(by_key(61), Some("C#4"));
        assert_eq!(by_key(69), Some("A4"));
        assert_eq!(by_key(127), Some("G9"));
    }

    #[test]
    fn ump_per_note_pitch_bend_center_is_zero_helper() {
        assert!(voice::ump_pb_raw_to_st(0x8000_0000).abs() < 1e-5);
        assert!((voice::ump_pb_raw_to_st(0xFFFF_FFFF) - 48.0).abs() < 0.01);
    }

    #[test]
    fn ump_per_note_pitch_bend_shifts_pitch() {
        let params = HelmiraParams::default();
        instant_amp(&params);
        params.set_plain(6, 1.0);
        params.set_plain(9, 4.0);
        params.set_plain(10, 0.0);
        let mut notes = NoteBuffer::new();
        notes.push(NoteEvent::on(0, 1, 60, 1.0));
        let mut ump = UmpBuffer::new();
        ump.push(2048, Ump::midi2_per_note_pitch_bend(0, 0, 60, 0xA000_0000));
        let mut bent = Helmira::init(&params, 48_000.0);
        let (bent, _, _) = render_with_ump(&mut bent, &params, notes.clone(), ump, 8192);
        let mut baseline = Helmira::init(&params, 48_000.0);
        let (baseline, _, _) = render_block(&mut baseline, &params, notes, 8192, 48_000.0);
        assert!(
            bent[..2048]
                .iter()
                .zip(&baseline[..2048])
                .all(|(a, b)| (a - b).abs() < 1e-6)
        );
        let bent_zc = zero_cross_count(&bent[2048..]) as f32;
        let baseline_zc = zero_cross_count(&baseline[2048..]) as f32;
        assert!(baseline_zc > 10.0);
        assert!((bent_zc / baseline_zc - 2.0).abs() < 0.15);
    }

    #[test]
    fn ump_per_note_pitch_bend_resets_on_retrigger() {
        let params = HelmiraParams::default();
        instant_amp(&params);
        params.set_plain(6, 1.0);
        params.set_plain(9, 4.0);
        params.set_plain(10, 0.0);
        let mut state = Helmira::init(&params, 48_000.0);
        let mut first = NoteBuffer::new();
        first.push(NoteEvent::on(0, 1, 60, 1.0));
        let mut ump = UmpBuffer::new();
        ump.push(0, Ump::midi2_per_note_pitch_bend(0, 0, 60, 0xA000_0000));
        let _ = render_with_ump(&mut state, &params, first, ump, 256);
        let mut retrigger = NoteBuffer::new();
        retrigger.push(NoteEvent::on(0, 1, 60, 1.0));
        let (got, _, _) = render_block(&mut state, &params, retrigger.clone(), 2048, 48_000.0);
        let mut fresh = Helmira::init(&params, 48_000.0);
        let (expected, _, _) = render_block(&mut fresh, &params, retrigger, 2048, 48_000.0);
        assert!(got.iter().zip(expected).all(|(a, b)| (a - b).abs() < 1e-6));
    }

    #[test]
    fn skeleton_clears_stereo_output() {
        let params = HelmiraParams::default();
        let mut state = Helmira::init(&params, 48_000.0);
        let (left, right, _) = render_block(&mut state, &params, NoteBuffer::new(), 16, 48_000.0);
        assert!(left.iter().chain(right.iter()).all(|sample| *sample == 0.0));
    }

    #[test]
    fn note_on_is_silent_before_sample_offset() {
        let params = HelmiraParams::default();
        instant_amp(&params);
        let mut state = Helmira::init(&params, 48_000.0);
        let mut notes = NoteBuffer::new();
        notes.push(NoteEvent::on(7, 1, 69, 1.0));
        let (left, right, _) = render_block(&mut state, &params, notes, 32, 48_000.0);
        assert!(left[..7].iter().chain(right[..7].iter()).all(|s| *s == 0.0));
        // Saw at phase 0 is a zero crossing; the event still starts at offset 7.
        assert!(left[7..].iter().any(|s| s.abs() > 1e-6));
        assert!(right[7..].iter().any(|s| s.abs() > 1e-6));
        assert!(left.iter().zip(right.iter()).all(|(l, r)| l == r));
        assert!(left.iter().chain(right.iter()).all(|s| s.is_finite()));
    }

    #[test]
    fn note_off_releases_only_matching_voice() {
        let params = HelmiraParams::default();
        instant_amp(&params);
        let mut state = Helmira::init(&params, 48_000.0);
        let mut notes = NoteBuffer::new();
        notes.push(NoteEvent::on(0, 1, 69, 1.0));
        let (left, _, _) = render_block(&mut state, &params, notes, 8, 48_000.0);
        assert!(left.iter().any(|s| s.abs() > 1e-6));

        let mut other = NoteBuffer::new();
        other.push(NoteEvent::off(0, 2, 60, 0.0));
        let (left, _, _) = render_block(&mut state, &params, other, 8, 48_000.0);
        assert!(left.iter().any(|s| s.abs() > 1e-6));

        let mut matching = NoteBuffer::new();
        matching.push(NoteEvent::off(0, 1, 69, 0.0));
        let (left, right, _) = render_block(&mut state, &params, matching, 8, 48_000.0);
        assert!(left.iter().chain(right.iter()).all(|s| *s == 0.0));
    }

    #[test]
    fn reset_silences_active_note() {
        let params = HelmiraParams::default();
        instant_amp(&params);
        let mut state = Helmira::init(&params, 48_000.0);
        let mut notes = NoteBuffer::new();
        notes.push(NoteEvent::on(0, 1, 69, 1.0));
        let (left, _, _) = render_block(&mut state, &params, notes, 32, 48_000.0);
        assert!(left.iter().any(|s| s.abs() > 1e-6));
        Helmira::reset(&mut state, &params, &AudioConfig::new(48_000.0, 32));
        let (left, right, _) = render_block(&mut state, &params, NoteBuffer::new(), 32, 48_000.0);
        assert!(left.iter().chain(right.iter()).all(|s| *s == 0.0));
    }

    #[test]
    fn one_sample_blocks_at_supported_rates() {
        let params = HelmiraParams::default();
        instant_amp(&params);
        for sample_rate in [44_100.0, 48_000.0, 96_000.0] {
            let mut state = Helmira::init(&params, sample_rate);
            let mut notes = NoteBuffer::new();
            notes.push(NoteEvent::on(0, 1, 60, 1.0));
            let mut energy = 0.0f32;
            for i in 0..16 {
                let incoming = if i == 0 {
                    notes.clone()
                } else {
                    NoteBuffer::new()
                };
                let (left, right, _) = render_block(&mut state, &params, incoming, 1, sample_rate);
                assert!(left[0].is_finite() && right[0].is_finite());
                energy += left[0].abs();
            }
            assert!(energy > 1e-6, "silent at {sample_rate}");
        }
    }

    #[test]
    fn midi_note_on_sounds_when_clap_notes_empty() {
        let params = HelmiraParams::default();
        instant_amp(&params);
        let mut state = Helmira::init(&params, 48_000.0);
        let mut midi = MidiBuffer::new();
        midi.push(3, MidiMessage::note_on(0, 69, 100));
        let (left, right, _) =
            render_with_midi(&mut state, &params, NoteBuffer::new(), midi, 32, 48_000.0);
        assert!(left[..3].iter().chain(right[..3].iter()).all(|s| *s == 0.0));
        assert!(left[3..].iter().any(|s| s.abs() > 1e-6));
    }

    #[test]
    fn pitch_bend_up_shifts_frequency() {
        let render = |bend: Option<u16>| {
            let params = HelmiraParams::default();
            instant_amp(&params);
            params.set_plain(202, 12.0);
            let mut state = Helmira::init(&params, 48_000.0);
            let mut notes = NoteBuffer::new();
            notes.push(NoteEvent::on(0, 1, 60, 1.0));
            let mut midi = MidiBuffer::new();
            if let Some(value) = bend {
                midi.push(0, MidiMessage::pitch_bend(0, value));
            }
            render_with_midi(&mut state, &params, notes, midi, 4096, 48_000.0).0
        };
        let count_crossings = |samples: &[f32]| {
            samples
                .windows(2)
                .filter(|pair| pair[0] <= 0.0 && pair[1] > 0.0)
                .count()
        };
        assert!(count_crossings(&render(Some(16_383))) > count_crossings(&render(None)));
    }

    #[test]
    fn pitch_bend_event_takes_effect_at_its_sample_offset() {
        let render = |bend_offset: Option<u32>| {
            let params = HelmiraParams::default();
            instant_amp(&params);
            params.set_plain(202, 12.0);
            let mut state = Helmira::init(&params, 48_000.0);
            let mut notes = NoteBuffer::new();
            notes.push(NoteEvent::on(0, 1, 60, 1.0));
            let mut midi = MidiBuffer::new();
            if let Some(offset) = bend_offset {
                midi.push(offset, MidiMessage::pitch_bend(0, 16_383));
            }
            render_with_midi(&mut state, &params, notes, midi, 1024, 48_000.0).0
        };
        let dry = render(None);
        let bent = render(Some(512));
        assert_eq!(&bent[..512], &dry[..512]);
        assert!(bent[512..].iter().zip(&dry[512..]).any(|(a, b)| a != b));
    }

    #[test]
    fn pitch_bend_range_zero_ignores_wheel_for_hard_bend() {
        let render = |bend: Option<u16>| {
            let params = HelmiraParams::default();
            instant_amp(&params);
            params.set_plain(202, 0.0);
            let mut state = Helmira::init(&params, 48_000.0);
            let mut notes = NoteBuffer::new();
            notes.push(NoteEvent::on(0, 1, 60, 1.0));
            let mut midi = MidiBuffer::new();
            if let Some(value) = bend {
                midi.push(0, MidiMessage::pitch_bend(0, value));
            }
            render_with_midi(&mut state, &params, notes, midi, 128, 48_000.0).0
        };
        assert_eq!(render(Some(16_383)), render(None));
    }

    #[test]
    fn pitch_bend_center_is_unity() {
        let render = |bend: Option<u16>| {
            let params = HelmiraParams::default();
            instant_amp(&params);
            params.set_plain(202, 12.0);
            let mut state = Helmira::init(&params, 48_000.0);
            let mut notes = NoteBuffer::new();
            notes.push(NoteEvent::on(0, 1, 60, 1.0));
            let mut midi = MidiBuffer::new();
            if let Some(value) = bend {
                midi.push(0, MidiMessage::pitch_bend(0, value));
            }
            render_with_midi(&mut state, &params, notes, midi, 128, 48_000.0).0
        };
        assert_eq!(render(Some(8192)), render(None));
    }

    #[test]
    fn clap_notes_take_precedence_over_midi() {
        let params = HelmiraParams::default();
        instant_amp(&params);
        let mut clap_only = Helmira::init(&params, 48_000.0);
        let mut mixed = Helmira::init(&params, 48_000.0);
        let mut notes = NoteBuffer::new();
        notes.push(NoteEvent::on(0, 1, 60, 1.0));
        let mut midi = MidiBuffer::new();
        midi.push(0, MidiMessage::note_on(0, 69, 100));
        let (expected, _, _) = render_block(&mut clap_only, &params, notes.clone(), 64, 48_000.0);
        let (got, _, _) = render_with_midi(&mut mixed, &params, notes, midi, 64, 48_000.0);
        assert!(expected.iter().any(|s| s.abs() > 1e-6));
        assert!(
            expected
                .iter()
                .zip(got.iter())
                .all(|(a, b)| (a - b).abs() < 1e-6)
        );
    }

    #[test]
    fn note_end_emitted_when_envelope_idle() {
        let params = HelmiraParams::default();
        instant_amp(&params);
        let mut state = Helmira::init(&params, 48_000.0);
        let mut notes = NoteBuffer::new();
        notes.push(NoteEvent::on(0, 7, 64, 1.0));
        notes.push(NoteEvent::off(4, 7, 64, 0.0));
        let (_, _, notes_out) = render_block(&mut state, &params, notes, 16, 48_000.0);
        let ends: Vec<_> = notes_out
            .iter()
            .filter(|ev| matches!(ev.kind, NoteEventKind::End))
            .collect();
        assert_eq!(ends.len(), 1);
        assert_eq!(ends[0].note_id, 7);
        assert_eq!(ends[0].key, 64);
    }

    // ===== Task 1: 32 Voice Pool =====

    #[test]
    fn plugin_reports_32_voice_capacity() {
        let info = Helmira::info();
        assert_eq!(info.voice_count, 32);
        assert_eq!(info.voice_capacity, 32);
    }

    #[test]
    fn two_note_ids_same_key_mix_independently() {
        let params = HelmiraParams::default();
        instant_amp(&params);
        let mut state = Helmira::init(&params, 48_000.0);
        let mut notes = NoteBuffer::new();
        notes.push(NoteEvent::on(0, 1, 69, 1.0));
        notes.push(NoteEvent::on(0, 2, 69, 1.0));
        let (left, right, _) = render_block(&mut state, &params, notes, 32, 48_000.0);
        assert!(left.iter().zip(right.iter()).all(|(l, r)| l == r));
        assert!(left.iter().chain(right.iter()).all(|s| s.is_finite()));
        assert!(left.iter().any(|s| s.abs() > 1e-6));
        let mut state_one = Helmira::init(&params, 48_000.0);
        let mut notes_one = NoteBuffer::new();
        notes_one.push(NoteEvent::on(0, 1, 69, 1.0));
        let (left_one, _right_one, _) =
            render_block(&mut state_one, &params, notes_one, 32, 48_000.0);
        assert!(
            left.iter()
                .zip(left_one.iter())
                .any(|(two, one)| (two - one).abs() > 1e-6)
        );
        let mut state_off1 = state;
        let mut notes_off1 = NoteBuffer::new();
        notes_off1.push(NoteEvent::off(0, 1, 69, 0.0));
        let (left_off1, _right_off1, _) =
            render_block(&mut state_off1, &params, notes_off1, 32, 48_000.0);
        assert!(left_off1.iter().any(|s| s.abs() > 1e-6));
        let mut notes_off2 = NoteBuffer::new();
        notes_off2.push(NoteEvent::off(0, 2, 69, 0.0));
        let (left_final, right_final, _) =
            render_block(&mut state_off1, &params, notes_off2, 32, 48_000.0);
        assert!(
            left_final
                .iter()
                .chain(right_final.iter())
                .all(|s| *s == 0.0)
        );
    }

    #[test]
    fn second_note_is_silent_before_its_offset() {
        let params = HelmiraParams::default();
        instant_amp(&params);
        let mut state_single = Helmira::init(&params, 48_000.0);
        let mut notes_single = NoteBuffer::new();
        notes_single.push(NoteEvent::on(0, 1, 60, 1.0));
        let (left_single, right_single, _) =
            render_block(&mut state_single, &params, notes_single, 32, 48_000.0);
        let mut state_two = Helmira::init(&params, 48_000.0);
        let mut notes_two = NoteBuffer::new();
        notes_two.push(NoteEvent::on(0, 1, 60, 1.0));
        notes_two.push(NoteEvent::on(7, 2, 64, 1.0));
        let (left_two, right_two, _) =
            render_block(&mut state_two, &params, notes_two, 32, 48_000.0);
        for i in 0..7 {
            assert!((left_single[i] - left_two[i]).abs() < 1e-6);
            assert!((right_single[i] - right_two[i]).abs() < 1e-6);
        }
        assert!(
            left_single[7..]
                .iter()
                .zip(left_two[7..].iter())
                .any(|(s, t)| (s - t).abs() > 1e-6)
        );
    }

    // ===== Task 2: Steal und freie Slots =====

    #[test]
    fn thirty_third_note_steals_slot_zero_and_emits_note_end() {
        let params = HelmiraParams::default();
        params.set_plain(201, 32.0);
        instant_amp(&params);
        let mut state = Helmira::init(&params, 48_000.0);
        let mut notes = NoteBuffer::new();
        for i in 0..32 {
            notes.push(NoteEvent::on(0, i + 1, (48 + i) as i16, 1.0));
        }
        notes.push(NoteEvent::on(8, 33, 90, 1.0));
        let (left, right, notes_out) = render_block(&mut state, &params, notes, 16, 48_000.0);
        assert!(left[..8].iter().any(|s| s.abs() > 1e-6));
        assert!(left[8..].iter().any(|s| s.abs() > 1e-6));
        assert!(left.iter().chain(right.iter()).all(|s| s.is_finite()));
        let ends: Vec<_> = notes_out
            .iter()
            .filter(|ev| matches!(ev.kind, NoteEventKind::End))
            .collect();
        assert_eq!(ends.len(), 1);
        assert_eq!(ends[0].note_id, 1);
        assert_eq!(ends[0].key, 48);
        assert_eq!(ends[0].sample_offset, 8);
    }

    #[test]
    fn steal_prefers_ungated_over_gated() {
        let params = HelmiraParams::default();
        params.set_plain(201, 32.0);
        params.set_plain(2, 0.0);
        params.set_plain(3, 0.0);
        params.set_plain(4, 1.0);
        params.set_plain(5, 1.0);
        let mut state = Helmira::init(&params, 48_000.0);
        let mut notes = NoteBuffer::new();
        for i in 0..32 {
            notes.push(NoteEvent::on(0, i + 1, (48 + i) as i16, 1.0));
        }
        notes.push(NoteEvent::off(0, 1, 48, 0.0));
        notes.push(NoteEvent::on(4, 33, 90, 1.0));
        let (left, _right, notes_out) = render_block(&mut state, &params, notes, 16, 48_000.0);
        assert!(left.iter().any(|s| s.abs() > 1e-6));
        let ends: Vec<_> = notes_out
            .iter()
            .filter(|ev| matches!(ev.kind, NoteEventKind::End))
            .collect();
        assert_eq!(ends.len(), 1);
        assert_eq!(ends[0].note_id, 1);
        assert_eq!(ends[0].key, 48);
    }

    #[test]
    fn idle_slot_reused_without_note_end() {
        let params = HelmiraParams::default();
        params.set_plain(201, 32.0);
        instant_amp(&params);
        let mut state = Helmira::init(&params, 48_000.0);
        let mut notes1 = NoteBuffer::new();
        for i in 0..32 {
            notes1.push(NoteEvent::on(0, i + 1, (48 + i) as i16, 1.0));
            notes1.push(NoteEvent::off(4, i + 1, (48 + i) as i16, 0.0));
        }
        let (_, _, notes_out1) = render_block(&mut state, &params, notes1, 16, 48_000.0);
        let ends1: Vec<_> = notes_out1
            .iter()
            .filter(|ev| matches!(ev.kind, NoteEventKind::End))
            .collect();
        assert_eq!(ends1.len(), 32);
        let mut notes2 = NoteBuffer::new();
        notes2.push(NoteEvent::on(0, 99, 60, 1.0));
        let (left, _right, notes_out2) = render_block(&mut state, &params, notes2, 16, 48_000.0);
        assert!(left.iter().any(|s| s.abs() > 1e-6));
        let ends2: Vec<_> = notes_out2
            .iter()
            .filter(|ev| matches!(ev.kind, NoteEventKind::End))
            .collect();
        assert_eq!(ends2.len(), 0);
    }

    // ===== Task 3: Wildcard-Off, Retrigger =====

    #[test]
    fn wildcard_off_releases_all_matching_voices() {
        let params = HelmiraParams::default();
        instant_amp(&params);
        let mut state = Helmira::init(&params, 48_000.0);
        let mut notes = NoteBuffer::new();
        notes.push(NoteEvent::on(0, 1, 60, 1.0));
        notes.push(NoteEvent::on(0, 2, 64, 1.0));
        let (left, _right, _) = render_block(&mut state, &params, notes, 8, 48_000.0);
        assert!(left.iter().any(|s| s.abs() > 1e-6));
        let mut notes_off = NoteBuffer::new();
        notes_off.push(NoteEvent::off(0, -1, -1, 0.0));
        let (left_off, right_off, _) = render_block(&mut state, &params, notes_off, 8, 48_000.0);
        assert!(left_off.iter().chain(right_off.iter()).all(|s| *s == 0.0));
    }

    #[test]
    fn same_note_id_retriggers_without_note_end() {
        let params = HelmiraParams::default();
        instant_amp(&params);
        let mut state = Helmira::init(&params, 48_000.0);
        let mut notes = NoteBuffer::new();
        notes.push(NoteEvent::on(0, 7, 60, 1.0));
        notes.push(NoteEvent::on(8, 7, 72, 1.0));
        let (left, right, notes_out) = render_block(&mut state, &params, notes, 16, 48_000.0);
        let ends: Vec<_> = notes_out
            .iter()
            .filter(|ev| matches!(ev.kind, NoteEventKind::End))
            .collect();
        assert_eq!(ends.len(), 0);
        let mut state_60 = Helmira::init(&params, 48_000.0);
        let mut notes_60 = NoteBuffer::new();
        notes_60.push(NoteEvent::on(0, 7, 60, 1.0));
        let (left_60, right_60, _) = render_block(&mut state_60, &params, notes_60, 16, 48_000.0);
        for i in 0..8 {
            assert!((left[i] - left_60[i]).abs() < 1e-6);
            assert!((right[i] - right_60[i]).abs() < 1e-6);
        }
        assert!(
            left[8..]
                .iter()
                .zip(left_60[8..].iter())
                .any(|(a, b)| (a - b).abs() > 1e-6)
        );
    }

    // ===== Task 4: CLAP Note-Expressions =====

    #[test]
    fn expression_volume_zero_silences_only_matching_voice() {
        let params = HelmiraParams::default();
        instant_amp(&params);
        let mut state_2only = Helmira::init(&params, 48_000.0);
        let mut notes_2only = NoteBuffer::new();
        notes_2only.push(NoteEvent::on(0, 2, 64, 1.0));
        let (left_2only, _right_2only, _) =
            render_block(&mut state_2only, &params, notes_2only, 16, 48_000.0);
        let mut state_muted = Helmira::init(&params, 48_000.0);
        let mut notes_mute = NoteBuffer::new();
        notes_mute.push(NoteEvent::on(0, 1, 60, 1.0));
        notes_mute.push(NoteEvent::on(0, 2, 64, 1.0));
        notes_mute.push(NoteEvent {
            sample_offset: 0,
            note_id: 1,
            port_index: 0,
            channel: 0,
            key: 60,
            kind: NoteEventKind::Expression {
                id: NoteExpression::Volume,
                value: 0.0,
            },
        });
        let (left_muted, _right_muted, _) =
            render_block(&mut state_muted, &params, notes_mute, 16, 48_000.0);
        assert!(left_muted.iter().any(|s| s.abs() > 1e-6));
        assert!(
            left_muted
                .iter()
                .zip(left_2only.iter())
                .all(|(a, b)| (a - b).abs() < 1e-4)
        );
    }

    #[test]
    fn expression_tuning_applies_after_sample_offset() {
        let params = HelmiraParams::default();
        instant_amp(&params);
        let mut state_tuning = Helmira::init(&params, 48_000.0);
        let mut notes_tuning = NoteBuffer::new();
        notes_tuning.push(NoteEvent::on(0, 1, 60, 1.0));
        notes_tuning.push(NoteEvent {
            sample_offset: 8,
            note_id: 1,
            port_index: 0,
            channel: 0,
            key: 60,
            kind: NoteEventKind::Expression {
                id: NoteExpression::Tuning,
                value: 12.0,
            },
        });
        let (left_tuning, right_tuning, _) =
            render_block(&mut state_tuning, &params, notes_tuning, 32, 48_000.0);
        let mut state_no_tuning = Helmira::init(&params, 48_000.0);
        let mut notes_no_tuning = NoteBuffer::new();
        notes_no_tuning.push(NoteEvent::on(0, 1, 60, 1.0));
        let (left_no_tuning, right_no_tuning, _) =
            render_block(&mut state_no_tuning, &params, notes_no_tuning, 32, 48_000.0);
        for i in 0..8 {
            assert!((left_tuning[i] - left_no_tuning[i]).abs() < 1e-6);
            assert!((right_tuning[i] - right_no_tuning[i]).abs() < 1e-6);
        }
        assert!(
            left_tuning[8..]
                .iter()
                .zip(left_no_tuning[8..].iter())
                .any(|(a, b)| (a - b).abs() > 1e-6)
        );
        assert!(
            left_tuning
                .iter()
                .chain(right_tuning.iter())
                .all(|s| s.is_finite())
        );
    }

    fn zero_cross_count(samples: &[f32]) -> usize {
        samples
            .windows(2)
            .filter(|w| (w[0] > 0.0) != (w[1] > 0.0))
            .count()
    }

    #[test]
    fn expression_vibrato_modulates_pitch_over_time() {
        let params = HelmiraParams::default();
        instant_amp(&params);
        params.set_plain(6, 1.0);
        params.set_plain(9, 4.0);
        params.set_plain(10, 0.0);
        params.set_plain(17, 0.0);

        let render = |expr: Option<(NoteExpression, f64)>, key: i16| {
            let mut state = Helmira::init(&params, 48_000.0);
            let mut notes = NoteBuffer::new();
            notes.push(NoteEvent::on(0, 1, key, 1.0));
            if let Some((id, value)) = expr {
                notes.push(NoteEvent {
                    sample_offset: 0,
                    note_id: 1,
                    port_index: 0,
                    channel: 0,
                    key,
                    kind: NoteEventKind::Expression { id, value },
                });
            }
            render_block(&mut state, &params, notes, 10_000, 48_000.0).0
        };

        let vibrato = render(Some((NoteExpression::Vibrato, 1.0)), 60);
        let baseline = render(None, 60);
        let static_detune = render(Some((NoteExpression::Tuning, 2.0)), 60);

        assert!(
            vibrato
                .iter()
                .zip(&baseline)
                .any(|(a, b)| (a - b).abs() > 1e-4)
        );

        // Half-period windows at ~5.5 Hz vibrato: pitch must move, unlike static +2 st.
        let w = 2_000;
        let half_period = 4_364; // round(48_000 / 5.5 / 2)
        let vib_zc_a = zero_cross_count(&vibrato[..w]) as f32;
        let vib_zc_b = zero_cross_count(&vibrato[half_period..half_period + w]) as f32;
        let det_zc_a = zero_cross_count(&static_detune[..w]) as f32;
        let det_zc_b = zero_cross_count(&static_detune[half_period..half_period + w]) as f32;
        assert!(vib_zc_a > 8.0 && vib_zc_b > 8.0, "vibrato windows silent");
        let vib_rel = (vib_zc_a - vib_zc_b).abs() / vib_zc_a.max(vib_zc_b);
        let det_rel = (det_zc_a - det_zc_b).abs() / det_zc_a.max(det_zc_b);
        assert!(
            vib_rel > 0.03,
            "vibrato zc stable ({vib_rel}); static detune not LFO"
        );
        assert!(
            vib_rel > det_rel + 0.015,
            "vibrato zc swing {vib_rel} not above static {det_rel}"
        );
    }

    #[test]
    fn expression_brightness_raises_cutoff_timbre() {
        let params = HelmiraParams::default();
        instant_amp(&params);
        params.set_plain(142, 1.0);
        params.set_plain(143, 50.0);
        params.set_plain(6, 1.0);
        params.set_plain(9, 4.0);
        params.set_plain(10, 0.0);
        let mut brighter = Helmira::init(&params, 48_000.0);
        let mut notes = NoteBuffer::new();
        notes.push(NoteEvent::on(0, 1, 60, 1.0));
        notes.push(NoteEvent {
            sample_offset: 0,
            note_id: 1,
            port_index: 0,
            channel: 0,
            key: 60,
            kind: NoteEventKind::Expression {
                id: NoteExpression::Brightness,
                value: 1.0,
            },
        });
        let (brighter, _, _) = render_block(&mut brighter, &params, notes, 2048, 48_000.0);

        let mut baseline = Helmira::init(&params, 48_000.0);
        let mut notes = NoteBuffer::new();
        notes.push(NoteEvent::on(0, 1, 60, 1.0));
        let (baseline, _, _) = render_block(&mut baseline, &params, notes, 2048, 48_000.0);

        assert!(
            brighter
                .iter()
                .zip(baseline)
                .any(|(a, b)| (a - b).abs() > 1e-4)
        );
    }

    #[test]
    fn expression_brightness_works_with_filter_off() {
        let params = HelmiraParams::default();
        instant_amp(&params);
        params.set_plain(142, 0.0);
        params.set_plain(6, 1.0);
        params.set_plain(9, 4.0);
        params.set_plain(10, 0.0);
        let mut brighter = Helmira::init(&params, 48_000.0);
        let mut notes = NoteBuffer::new();
        notes.push(NoteEvent::on(0, 1, 60, 1.0));
        notes.push(NoteEvent {
            sample_offset: 0,
            note_id: 1,
            port_index: 0,
            channel: 0,
            key: 60,
            kind: NoteEventKind::Expression {
                id: NoteExpression::Brightness,
                value: 1.0,
            },
        });
        let (brighter, _, _) = render_block(&mut brighter, &params, notes, 2048, 48_000.0);

        let mut baseline = Helmira::init(&params, 48_000.0);
        let mut notes = NoteBuffer::new();
        notes.push(NoteEvent::on(0, 1, 60, 1.0));
        let (baseline, _, _) = render_block(&mut baseline, &params, notes, 2048, 48_000.0);

        assert!(
            brighter
                .iter()
                .zip(baseline)
                .any(|(a, b)| (a - b).abs() > 1e-4),
            "brightness silent when filter off"
        );
    }

    #[test]
    fn expression_expression_zero_silences_like_volume() {
        let params = HelmiraParams::default();
        instant_amp(&params);
        let mut state = Helmira::init(&params, 48_000.0);
        let mut notes = NoteBuffer::new();
        notes.push(NoteEvent::on(0, 1, 60, 1.0));
        notes.push(NoteEvent {
            sample_offset: 0,
            note_id: 1,
            port_index: 0,
            channel: 0,
            key: 60,
            kind: NoteEventKind::Expression {
                id: NoteExpression::Expression,
                value: 0.0,
            },
        });
        let (left, right, _) = render_block(&mut state, &params, notes, 32, 48_000.0);
        assert!(left.iter().chain(&right).all(|sample| sample.abs() < 1e-7));
    }

    #[test]
    fn expression_pan_right_leaves_left_silent() {
        let params = HelmiraParams::default();
        params.set_plain(1, 1.0);
        instant_amp(&params);
        let mut state = Helmira::init(&params, 48_000.0);
        let mut notes = NoteBuffer::new();
        notes.push(NoteEvent::on(0, 1, 69, 1.0));
        notes.push(NoteEvent {
            sample_offset: 0,
            note_id: 1,
            port_index: 0,
            channel: 0,
            key: 69,
            kind: NoteEventKind::Expression {
                id: NoteExpression::Pan,
                value: 1.0,
            },
        });
        let (left, right, _) = render_block(&mut state, &params, notes, 32, 48_000.0);
        assert!(left.iter().all(|s| s.abs() < 1e-7));
        assert!(right.iter().any(|s| s.abs() > 1e-6));
        assert!(left.iter().zip(right.iter()).any(|(l, r)| l != r));
    }

    #[test]
    fn expression_wildcard_hits_all_assigned() {
        let params = HelmiraParams::default();
        instant_amp(&params);
        let mut state = Helmira::init(&params, 48_000.0);
        let mut notes = NoteBuffer::new();
        notes.push(NoteEvent::on(0, 1, 60, 1.0));
        notes.push(NoteEvent::on(0, 2, 64, 1.0));
        let (left, _right, _) = render_block(&mut state, &params, notes, 8, 48_000.0);
        assert!(left.iter().any(|s| s.abs() > 1e-6));
        let mut notes_expr = NoteBuffer::new();
        notes_expr.push(NoteEvent {
            sample_offset: 0,
            note_id: -1,
            port_index: 0,
            channel: 0,
            key: -1,
            kind: NoteEventKind::Expression {
                id: NoteExpression::Volume,
                value: 0.0,
            },
        });
        let (left_expr, right_expr, _) =
            render_block(&mut state, &params, notes_expr, 16, 48_000.0);
        assert!(left_expr.iter().chain(right_expr.iter()).all(|s| *s == 0.0));
    }

    #[test]
    fn retrigger_starts_untuned_after_prior_tuning() {
        let params = HelmiraParams::default();
        instant_amp(&params);
        let mut tuned = Helmira::init(&params, 48_000.0);
        let mut notes = NoteBuffer::new();
        notes.push(NoteEvent::on(0, 7, 60, 1.0));
        notes.push(NoteEvent {
            sample_offset: 0,
            note_id: 7,
            port_index: 0,
            channel: 0,
            key: 60,
            kind: NoteEventKind::Expression {
                id: NoteExpression::Tuning,
                value: 12.0,
            },
        });
        notes.push(NoteEvent::on(8, 7, 72, 1.0));
        let (left, _, _) = render_block(&mut tuned, &params, notes, 16, 48_000.0);

        let mut fresh = Helmira::init(&params, 48_000.0);
        let mut only_72 = NoteBuffer::new();
        only_72.push(NoteEvent::on(0, 7, 72, 1.0));
        let (expected, _, _) = render_block(&mut fresh, &params, only_72, 8, 48_000.0);
        assert!(
            left[8..]
                .iter()
                .zip(expected.iter())
                .all(|(a, b)| (a - b).abs() < 1e-6)
        );
    }
}

#[cfg(feature = "clap")]
aura::export!(Helmira);

#[cfg(feature = "vst3")]
aura::export_vst3!(Helmira);
