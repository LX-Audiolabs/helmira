//! 32-voice polyphonic pool: AURA oscillators, Helm-style unison, feedback, and ADSR.

use std::ops::Range;
use std::sync::atomic::Ordering;

use aura::Tuning;
use aura::dsp::dc_blocker::DcBlocker;
use aura::dsp::delay::DelayLine;
use aura::dsp::dsp_util::db_to_amplitude;
use aura::dsp::effects::{Distortion, DistortionType};
use aura::dsp::envelope::Adsr;
use aura::dsp::filter::{
    BiquadFilter, FilterType, MoogLadder, StateVariableFilter, SteinerParkerFilter, SvfOutput,
};
use aura::dsp::mod_route_table::{ModRoute, ModRouteTable};
use aura::dsp::modulation::{Lfo, LfoShape};
use aura::dsp::oscillator::{Oscillator, Waveform};
use aura::dsp::panning::{PanLaw, unison_voice_pan_gains};
use aura::dsp::smoothing::ParamSmoother;
use aura::dsp::synth::formant::Vowel;
use aura::dsp::tempo::{hz_from_tempo, phase_from_beats};
use aura::midi::MidiStatus;
use aura::midi::midi_note_to_freq;
use aura::prelude::*;

use crate::HelmiraParams;
use crate::adsr_shape::{EnvShapeTrack, StageShapes, next_shaped};
use crate::arp::{ArpEngine, ArpEvent, ArpInputAddress, ArpOutBuf, ArpPattern};
use crate::fx_bus::BusReverb;

#[cfg(test)]
#[path = "preview_tests.rs"]
mod preview_tests;

const MAX_VOICES: usize = 32;
const MAX_UNISON: usize = 15;
const FEEDBACK_DELAY_LEN: usize = 8192;
const MAX_FEEDBACK_SAMPLES: f32 = 8000.0;
const STUTTER_MAX_SAMPLES: usize = 48_000;
const STUTTER_MAX_SAMPLES_F: f32 = 48_000.0;
const MAX_DELAY_SAMPLES: usize = 291_000;
const MAX_DELAY_SAMPLES_F: f32 = 290_999.0;
// 100 ms pre-delay headroom at 192 kHz.
const MAX_PRE_DELAY_SAMPLES: usize = 19_200;
const MAX_PRE_DELAY_SAMPLES_F: f32 = 19_199.0;
const FALLBACK_SR: f32 = 44_100.0;
const FALLBACK_HZ: f32 = 440.0;
const FALLBACK_BPM: f32 = 120.0;
const SYNCED_FREQ_RATIOS: [f32; 12] = [
    1.0 / 128.0,
    1.0 / 64.0,
    1.0 / 32.0,
    1.0 / 16.0,
    1.0 / 8.0,
    1.0 / 4.0,
    1.0 / 2.0,
    1.0,
    2.0,
    4.0,
    8.0,
    16.0,
];

const SRC_AMP_ENV: u16 = 0;
const SRC_MOD_ENV: u16 = 1;
const SRC_FIL_ENV: u16 = 2;
const SRC_POLY_LFO: u16 = 3;
const SRC_MONO_LFO_1: u16 = 4;
const SRC_MONO_LFO_2: u16 = 5;
const SRC_RANDOM: u16 = 6;
const SRC_SMOOTH_RANDOM: u16 = 7;
const SRC_STEP_SEQ: u16 = 8;
const SRC_VELOCITY: u16 = 9;
const SRC_AFTERTOUCH: u16 = 10;
const SRC_NOTE: u16 = 11;
const SRC_MOD_WHEEL: u16 = 12;
const SRC_PITCH_WHEEL: u16 = 13;
const DST_PITCH: u16 = 0;
const DST_AMP: u16 = 1;
const DST_FIL_CUTOFF: u16 = 2;
const DST_OSC1_VOLUME: u16 = 3;
const DST_OSC2_VOLUME: u16 = 4;
const DST_SUB_VOLUME: u16 = 5;
const DST_NOISE_VOLUME: u16 = 6;
const DST_CROSS_MOD: u16 = 7;
const DST_FEEDBACK: u16 = 8;
const DST_OSC1_TRANSPOSE: u16 = 9;
const DST_OSC2_TRANSPOSE: u16 = 10;
const DST_OSC1_TUNE: u16 = 11;
const DST_OSC2_TUNE: u16 = 12;
const D_MAX: u16 = 85;
const MAX_POLY_ROUTE_DELTAS: usize = 16;
const USER_ROUTE_COUNT: u32 = 16;

const ADAA_EPS: f32 = 1e-5;

/// Stable antiderivative building block: ln(cosh(x)) without exp overflow.
#[inline]
fn ln_cosh(x: f32) -> f32 {
    let ax = x.abs();
    // ln(cosh(x)) = |x| + ln(1 + exp(-2|x|)) - ln(2)
    ax + (-2.0 * ax).exp().ln_1p() - std::f32::consts::LN_2
}

/// Antiderivative of tanh(k * x): F(x) = (1/k) * ln(cosh(k * x)).
#[inline]
fn soft_clip_tanh_antideriv(x: f32, k: f32) -> f32 {
    if k.abs() < 1e-8 {
        // Series: tanh(k x) ≈ k x ⇒ F ≈ 0.5 k x²
        0.5 * k * x * x
    } else {
        ln_cosh(k * x) / k
    }
}

/// 1st-order ADAA of `soft_clip_tanh(sample, drive)` = tanh(drive * sample).
/// Updates `x1` to the current sample. Epsilon branch falls back to endpoint mean.
#[inline]
fn soft_clip_tanh_adaa(sample: f32, drive: f32, x1: &mut f32) -> f32 {
    let x = if sample.is_finite() { sample } else { 0.0 };
    let k = if drive.is_finite() { drive } else { 0.0 };
    if k == 0.0 {
        *x1 = x;
        return 0.0;
    }
    let x_prev = *x1;
    *x1 = x;
    let dx = x - x_prev;
    if dx.abs() < ADAA_EPS {
        return 0.5 * ((k * x).tanh() + (k * x_prev).tanh());
    }
    let y = (soft_clip_tanh_antideriv(x, k) - soft_clip_tanh_antideriv(x_prev, k)) / dx;
    if y.is_finite() { y } else { (k * x).tanh() }
}

fn make_filter(sample_rate: f32) -> StateVariableFilter {
    let frequency = (sample_rate * 0.1).min(1000.0);
    StateVariableFilter::new(frequency, 0.707, sample_rate)
        .unwrap_or_else(|_| unreachable!("sanitized sample rate permits valid SVF parameters"))
}

fn make_ladder(sample_rate: f32) -> MoogLadder {
    MoogLadder::new(sample_rate, (sample_rate * 0.1).min(1000.0), 0.0)
        .unwrap_or_else(|_| unreachable!("sanitized sample rate permits valid ladder parameters"))
}

fn make_steiner(sample_rate: f32) -> SteinerParkerFilter {
    SteinerParkerFilter::new(sample_rate, (sample_rate * 0.1).min(1000.0), 0.0)
        .unwrap_or_else(|_| unreachable!("sanitized sample rate permits valid Steiner parameters"))
}

fn engine_index(raw: f32) -> u8 {
    match if raw.is_finite() {
        raw.round().clamp(0.0, 2.0)
    } else {
        0.0
    } {
        1.0 => 1,
        2.0 => 2,
        _ => 0,
    }
}

fn make_shelf_type(filter_type: FilterType, sample_rate: f32) -> BiquadFilter {
    BiquadFilter::new(
        filter_type,
        sample_rate,
        (sample_rate * 0.1).min(1000.0),
        1.0,
    )
    .unwrap_or_else(|_| unreachable!("sanitized sample rate permits valid biquad parameters"))
}

fn filter_drive_lin(drive_db: f32) -> f32 {
    let drive_db = if drive_db.is_finite() { drive_db } else { 0.0 };
    db_to_amplitude(drive_db.clamp(-60.0, 24.0))
}

fn style_index(raw: f32) -> u8 {
    match if raw.is_finite() {
        raw.round().clamp(0.0, 2.0)
    } else {
        0.0
    } {
        0.0 => 0,
        1.0 => 1,
        _ => 2,
    }
}

fn shelf_index(raw: f32) -> u8 {
    style_index(raw)
}

/// Helm SH style maps resonance 0…1 → shelf gain −24…+24 dB (linear).
/// Drive stays pre-filter drive tanh only — not shelf gain.
#[inline]
fn shelf_gain_db_from_resonance(resonance: f32) -> f32 {
    let t = if resonance.is_finite() {
        resonance.clamp(0.0, 1.0)
    } else {
        0.5
    };
    -24.0 + 48.0 * t
}

fn cascade_q(q: f32) -> f32 {
    q.sqrt().clamp(0.1, 16.0)
}

fn formant_corner_params(x: f32, y: f32) -> [(f32, f32, f32); 3] {
    let x = if x.is_finite() {
        x.clamp(0.0, 1.0)
    } else {
        0.5
    };
    let y = if y.is_finite() {
        y.clamp(0.0, 1.0)
    } else {
        0.5
    };
    let vowels = [
        Vowel::A.formants(),
        Vowel::E.formants(),
        Vowel::O.formants(),
        Vowel::I.formants(),
    ];
    let weights = [(1.0 - x) * (1.0 - y), x * (1.0 - y), (1.0 - x) * y, x * y];
    std::array::from_fn(|formant| {
        let mut params = (0.0, 0.0, 0.0);
        for (vowel, weight) in vowels.iter().zip(weights) {
            params.0 += vowel[formant].0 * weight;
            params.1 += vowel[formant].1 * weight;
            params.2 += vowel[formant].2 * weight;
        }
        params
    })
}

fn apply_distortion(
    params: &HelmiraParams,
    routes: &SparseModAccum,
    buffer: &mut AudioBuffer<'_, f32>,
    from: usize,
    to: usize,
) {
    if params.distortion_on.value() < 0.5 {
        return;
    }
    let kind = if params.distortion_type.value().is_finite() {
        params.distortion_type.value().round().clamp(0.0, 3.0)
    } else {
        0.0
    };
    let drive_db = if params.distortion_drive.value().is_finite() {
        (params.distortion_drive.value() + routes.amount(68)).clamp(-30.0, 30.0)
    } else {
        0.0
    };
    let mix = if params.distortion_mix.value().is_finite() {
        (params.distortion_mix.value() + routes.amount(69)).clamp(0.0, 1.0)
    } else {
        1.0
    };
    if kind == 3.0 {
        // Product-local SinFold: sin(x) after drive gain, x clamped to [-π, π].
        let gain = db_to_amplitude(drive_db);
        for channel in 0..buffer.num_outputs() {
            for sample in &mut buffer.output(channel)[from..to] {
                let input = if sample.is_finite() { *sample } else { 0.0 };
                let folded = (input * gain)
                    .clamp(-std::f32::consts::PI, std::f32::consts::PI)
                    .sin();
                let output = input * (1.0 - mix) + folded * mix;
                *sample = if output.is_finite() { output } else { 0.0 };
            }
        }
        return;
    }
    let distortion_type = match kind {
        0.0 => DistortionType::SoftClip,
        1.0 => DistortionType::HardClip,
        _ => DistortionType::WaveFold,
    };
    let distortion = Distortion::new(distortion_type, db_to_amplitude(drive_db), mix);
    for channel in 0..buffer.num_outputs() {
        for sample in &mut buffer.output(channel)[from..to] {
            let input = if sample.is_finite() { *sample } else { 0.0 };
            let output = distortion.process_sample(input);
            *sample = if output.is_finite() { output } else { 0.0 };
        }
    }
}

fn equal_power_mix(mix: f32) -> (f32, f32) {
    let mix = if mix.is_finite() {
        mix.clamp(0.0, 1.0)
    } else {
        0.5
    };
    ((1.0 - mix).sqrt(), mix.sqrt())
}

#[derive(Clone, Copy)]
struct DelaySmoother {
    feedback: f32,
    dry: f32,
    wet: f32,
    delay_l_samples: f32,
    delay_r_samples: f32,
    initialized: bool,
}

impl Default for DelaySmoother {
    fn default() -> Self {
        Self {
            feedback: 0.0,
            dry: 1.0,
            wet: 0.0,
            delay_l_samples: 1.0,
            delay_r_samples: 1.0,
            initialized: false,
        }
    }
}

impl DelaySmoother {
    fn advance(
        &mut self,
        coeff: f32,
        feedback: f32,
        dry: f32,
        wet: f32,
        delay_l_samples: f32,
        delay_r_samples: f32,
    ) {
        if !self.initialized {
            self.feedback = feedback;
            self.dry = dry;
            self.wet = wet;
            self.delay_l_samples = delay_l_samples;
            self.delay_r_samples = delay_r_samples;
            self.initialized = true;
            return;
        }
        self.feedback += coeff * (feedback - self.feedback);
        self.dry += coeff * (dry - self.dry);
        self.wet += coeff * (wet - self.wet);
        self.delay_l_samples += coeff * (delay_l_samples - self.delay_l_samples);
        self.delay_r_samples += coeff * (delay_r_samples - self.delay_r_samples);
    }
}

fn delay_step_count(raw: f32) -> f32 {
    if raw.is_finite() {
        raw.round().clamp(1.0, 16.0)
    } else {
        1.0
    }
}

#[allow(clippy::too_many_arguments)]
fn apply_delay(
    params: &HelmiraParams,
    routes: &SparseModAccum,
    buffer: &mut AudioBuffer<'_, f32>,
    range: Range<usize>,
    sample_rate: f32,
    bpm: f32,
    delay_l: &mut DelayLine,
    delay_r: &mut DelayLine,
    damp_l: &mut f32,
    damp_r: &mut f32,
    smoother: &mut DelaySmoother,
) {
    if params.delay_on.value() < 0.5 {
        return;
    }
    let delay_frequency = params.delay_frequency.value() + routes.amount(72);
    let synced = sync_mode(params.delay_sync.value()) != 0;
    let frequency = if !synced {
        helm_exp_hz(delay_frequency)
    } else {
        helm_tempo_hz(bpm, params.delay_tempo.value(), params.delay_sync.value())
    };
    let steps_l = if synced {
        delay_step_count(params.delay_steps_l.value())
    } else {
        1.0
    };
    let base_delay = (sample_rate / frequency * steps_l).clamp(1.0, MAX_DELAY_SAMPLES_F);
    let frequency_r = if !synced {
        helm_exp_hz(params.delay_frequency_r.value())
    } else {
        helm_tempo_hz(bpm, params.delay_tempo_r.value(), params.delay_sync.value())
    };
    let steps_r = if synced {
        delay_step_count(params.delay_steps_r.value())
    } else {
        1.0
    };
    let base_delay_r = (sample_rate / frequency_r * steps_r).clamp(1.0, MAX_DELAY_SAMPLES_F);
    let spread = if params.delay_spread.value().is_finite() {
        (params.delay_spread.value() + routes.amount(73)).clamp(-1.0, 1.0)
    } else {
        0.0
    };
    let feedback = if params.delay_feedback.value().is_finite() {
        (params.delay_feedback.value() + routes.amount(70)).clamp(-1.0, 1.0)
    } else {
        0.0
    };
    let mix = if params.delay_dry_wet.value().is_finite() {
        (params.delay_dry_wet.value() + routes.amount(71)).clamp(0.0, 1.0)
    } else {
        0.5
    };
    let damp = if params.delay_damp.value().is_finite() {
        (params.delay_damp.value() + routes.amount(74)).clamp(0.0, 1.0)
    } else {
        0.0
    };
    let style = if params.delay_style.value().is_finite() {
        params.delay_style.value().round().clamp(0.0, 1.0)
    } else {
        0.0
    };
    // One-pole lowpass in the feedback loop. damp 0 = bypass, damp 1 = heavy rolloff.
    let coeff = 1.0 - damp * damp;
    let delay_l_samples = (base_delay * (1.0 - spread * 0.5)).clamp(1.0, MAX_DELAY_SAMPLES_F);
    let delay_r_samples = (base_delay_r * (1.0 + spread * 0.5)).clamp(1.0, MAX_DELAY_SAMPLES_F);
    let (dry, wet) = equal_power_mix(mix);
    let smoothing = 1.0 - (-1.0 / (sample_rate.max(1.0) * 0.01)).exp();

    // shortcut: denorm flush relies on AURA FtzDazGuard at process edge; keep write sanitize so a NaN cannot poison the delay line.
    if buffer.num_outputs() == 1 {
        for sample in &mut buffer.output(0)[range] {
            smoother.advance(smoothing, feedback, dry, wet, base_delay, base_delay);
            let input = if sample.is_finite() { *sample } else { 0.0 };
            let delayed = delay_l.read(smoother.delay_l_samples);
            *damp_l += coeff * (delayed - *damp_l);
            let written = input + *damp_l * smoother.feedback;
            delay_l.write(if written.is_finite() { written } else { 0.0 });
            *sample = input * smoother.dry + delayed * smoother.wet;
        }
        return;
    }

    for index in range {
        smoother.advance(
            smoothing,
            feedback,
            dry,
            wet,
            delay_l_samples,
            delay_r_samples,
        );
        let in_l = if buffer.output(0)[index].is_finite() {
            buffer.output(0)[index]
        } else {
            0.0
        };
        let in_r = if buffer.output(1)[index].is_finite() {
            buffer.output(1)[index]
        } else {
            0.0
        };
        let d_l = delay_l.read(smoother.delay_l_samples);
        let d_r = delay_r.read(smoother.delay_r_samples);
        *damp_l += coeff * (d_l - *damp_l);
        *damp_r += coeff * (d_r - *damp_r);
        let (w_l, w_r) = if style == 1.0 {
            (
                in_l + *damp_r * smoother.feedback,
                in_r + *damp_l * smoother.feedback,
            )
        } else {
            (
                in_l + *damp_l * smoother.feedback,
                in_r + *damp_r * smoother.feedback,
            )
        };
        delay_l.write(if w_l.is_finite() { w_l } else { 0.0 });
        delay_r.write(if w_r.is_finite() { w_r } else { 0.0 });
        buffer.output(0)[index] = in_l * smoother.dry + d_l * smoother.wet;
        buffer.output(1)[index] = in_r * smoother.dry + d_r * smoother.wet;
    }
}

fn map_reverb_damping(value: f32) -> f32 {
    if value.is_finite() {
        value.clamp(0.0, 1.0)
    } else {
        0.5
    }
}

fn map_reverb_size(value: f32) -> f32 {
    if value.is_finite() {
        value.clamp(0.0, 1.0)
    } else {
        0.5
    }
}

fn map_pre_delay_samples(ms: f32, sample_rate: f32) -> f32 {
    let ms = if ms.is_finite() {
        ms.clamp(0.0, 100.0)
    } else {
        0.0
    };
    (ms * sample_rate / 1000.0).clamp(0.0, MAX_PRE_DELAY_SAMPLES_F)
}

fn make_reverb(sample_rate: f32, damping: f32, time: f32, size: f32) -> BusReverb {
    let mut reverb = BusReverb::new(sample_rate);
    reverb.set_damping(damping);
    reverb.set_size(map_reverb_size(size));
    reverb.set_time(time);
    reverb
}

fn apply_dc(
    buffer: &mut AudioBuffer<'_, f32>,
    range: Range<usize>,
    dc_l: &mut DcBlocker,
    dc_r: &mut DcBlocker,
) {
    // shortcut: exact-zero snap is product silence-test policy; AURA DcBlocker has none.
    if buffer.num_outputs() == 1 {
        for sample in &mut buffer.output(0)[range] {
            let input = if sample.is_finite() { *sample } else { 0.0 };
            if input == 0.0 {
                dc_l.reset();
                *sample = 0.0;
            } else {
                *sample = dc_l.process(input);
            }
        }
    } else {
        for index in range {
            let left_input = if buffer.output(0)[index].is_finite() {
                buffer.output(0)[index]
            } else {
                0.0
            };
            if left_input == 0.0 {
                dc_l.reset();
                buffer.output(0)[index] = 0.0;
            } else {
                buffer.output(0)[index] = dc_l.process(left_input);
            }
            let right_input = if buffer.output(1)[index].is_finite() {
                buffer.output(1)[index]
            } else {
                0.0
            };
            if right_input == 0.0 {
                dc_r.reset();
                buffer.output(1)[index] = 0.0;
            } else {
                buffer.output(1)[index] = dc_r.process(right_input);
            }
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn apply_reverb(
    params: &HelmiraParams,
    routes: &SparseModAccum,
    buffer: &mut AudioBuffer<'_, f32>,
    range: Range<usize>,
    sample_rate: f32,
    reverb: &mut BusReverb,
    pre_delay_l: &mut DelayLine,
    pre_delay_r: &mut DelayLine,
) {
    if params.reverb_on.value() < 0.5 {
        return;
    }
    reverb.set_damping(map_reverb_damping(
        params.reverb_damping.value() + routes.amount(75),
    ));
    reverb.set_size(map_reverb_size(
        params.reverb_size.value() + routes.amount(79),
    ));
    reverb.set_time(params.reverb_feedback.value() + routes.amount(77));
    reverb.set_width(params.reverb_width.value());
    let pre_delay_samples = map_pre_delay_samples(
        params.reverb_pre_delay.value() + routes.amount(78),
        sample_rate,
    );
    let mix = if params.reverb_dry_wet.value().is_finite() {
        (params.reverb_dry_wet.value() + routes.amount(76)).clamp(0.0, 1.0)
    } else {
        0.5
    };
    let (dry_gain, wet_gain) = equal_power_mix(mix);
    if buffer.num_outputs() == 1 {
        for index in range {
            let dry_sample = buffer.output(0)[index];
            let input = if dry_sample.is_finite() {
                dry_sample
            } else {
                0.0
            };
            pre_delay_l.write(input);
            pre_delay_r.write(input);
            let delayed_l = pre_delay_l.read(pre_delay_samples);
            let delayed_r = pre_delay_r.read(pre_delay_samples);
            let (wet_l, wet_r) = reverb.process_lr(delayed_l, delayed_r);
            let wet_sample = 0.5 * (wet_l + wet_r);
            let output = dry_sample * dry_gain + wet_sample * wet_gain;
            buffer.output(0)[index] = if output.is_finite() { output } else { 0.0 };
        }
    } else {
        for index in range {
            let dry_l = buffer.output(0)[index];
            let dry_r = buffer.output(1)[index];
            pre_delay_l.write(if dry_l.is_finite() { dry_l } else { 0.0 });
            pre_delay_r.write(if dry_r.is_finite() { dry_r } else { 0.0 });
            let delayed_l = pre_delay_l.read(pre_delay_samples);
            let delayed_r = pre_delay_r.read(pre_delay_samples);
            let (wet_l, wet_r) = reverb.process_lr(delayed_l, delayed_r);
            let left = dry_l * dry_gain + wet_l * wet_gain;
            let right = dry_r * dry_gain + wet_r * wet_gain;
            buffer.output(0)[index] = if left.is_finite() { left } else { 0.0 };
            buffer.output(1)[index] = if right.is_finite() { right } else { 0.0 };
        }
    }
}

fn make_formant_filters(sample_rate: f32) -> ([[BiquadFilter; 3]; 2], [f32; 3]) {
    let params = formant_corner_params(0.5, 0.5);
    let filters = std::array::from_fn(|_| {
        std::array::from_fn(|index| {
            let frequency = params[index].0.min(sample_rate * 0.49).max(0.1);
            let q = (frequency / params[index].1).clamp(0.1, 64.0);
            BiquadFilter::new(FilterType::BandPass, sample_rate, frequency, q).unwrap_or_else(
                |_| unreachable!("sanitized sample rate permits valid formant parameters"),
            )
        })
    });
    (filters, std::array::from_fn(|index| params[index].2))
}

fn resonance_to_q(magnitude: f32) -> f32 {
    let magnitude = if magnitude.is_finite() {
        magnitude.clamp(0.0, 1.0)
    } else {
        0.5
    };
    (2.0_f32.powf(-1.0 + 5.0 * magnitude)).clamp(0.1, 16.0)
}

fn midi_note_hz(note: f32) -> f32 {
    if note.is_finite() {
        440.0 * 2.0_f32.powf((note - 69.0) / 12.0)
    } else {
        440.0
    }
}

#[allow(clippy::too_many_arguments)]
fn filter_cutoff_hz(
    cutoff_midi: f32,
    keytrack: f32,
    key: i16,
    tuning: f32,
    fil_env: f32,
    fil_env_depth: f32,
    route_cutoff: f32,
    sample_rate: f32,
) -> f32 {
    let finite_or_zero = |value: f32| if value.is_finite() { value } else { 0.0 };
    let keytrack = finite_or_zero(keytrack).clamp(-1.0, 1.0);
    let midi = cutoff_midi
        + keytrack * (f32::from(key) + finite_or_zero(tuning) - 64.0)
        + finite_or_zero(fil_env) * finite_or_zero(fil_env_depth)
        + finite_or_zero(route_cutoff);
    let sample_rate = if sample_rate.is_finite() && sample_rate > 2.1 {
        sample_rate
    } else {
        FALLBACK_SR
    };
    midi_note_hz(midi).clamp(1.0, sample_rate * 0.49)
}

fn svf_pass_blend_weights(blend: f32) -> (f32, f32, f32) {
    let blend = if blend.is_finite() { blend } else { 0.0 };
    (
        (1.0 - blend).clamp(0.0, 1.0).sqrt(),
        (1.0 - (blend - 1.0).abs()).clamp(0.0, 1.0).sqrt(),
        (blend - 1.0).clamp(0.0, 1.0).sqrt(),
    )
}

fn mix_svf_helm(out: &SvfOutput, audio: f32, blend: f32) -> f32 {
    if !audio.is_finite()
        || !out.low_pass.is_finite()
        || !out.band_pass.is_finite()
        || !out.high_pass.is_finite()
    {
        return 0.0;
    }
    let (low, band, high) = svf_pass_blend_weights(blend);
    let mixed = low * out.low_pass + band * out.band_pass + high * out.high_pass;
    if mixed.is_finite() { mixed } else { 0.0 }
}

fn mix_steiner(filter: &mut SteinerParkerFilter, audio: f32, blend: f32) -> f32 {
    if !audio.is_finite() {
        return 0.0;
    }
    // Steiner jacks are input feeds into one SK node, not Helmholtz LP/BP/HP outputs.
    let (low, band, high) = svf_pass_blend_weights(blend);
    let mixed = filter.process_sample(audio * low, audio * band, audio * high);
    if mixed.is_finite() { mixed } else { 0.0 }
}

fn steiner_resonance(magnitude: f32) -> f32 {
    let magnitude = if magnitude.is_finite() {
        magnitude.clamp(0.0, 1.0)
    } else {
        0.0
    };
    magnitude * 1.5
}

#[derive(Clone, Copy)]
struct DrivenFilterParams {
    style: usize,
    drive: f32,
    tanh_on: bool,
    cutoff: f32,
    q: f32,
    resonance: f32,
    blend: f32,
    shelf_index: usize,
    /// Precomputed Moog makeup when style == 3.
    moog_makeup: f32,
}

#[derive(Clone, Copy, Default)]
struct FilterAdaaState {
    drive: f32,
    cascade: f32,
}

/// Apply coeffs once per host sample (both channels share values).
fn apply_driven_filter_coeffs(
    params: DrivenFilterParams,
    filters: &mut [StateVariableFilter; 2],
    filters2: &mut [StateVariableFilter; 2],
    ladders: &mut [MoogLadder; 2],
    steiners: &mut [SteinerParkerFilter; 2],
    shelves: &mut [[BiquadFilter; 3]; 2],
) {
    match params.style {
        3 => {
            let q = params.resonance.clamp(0.0, 1.0) * 0.95;
            for ladder in ladders.iter_mut() {
                ladder.set_cutoff_q(params.cutoff, q);
            }
        }
        4 => {
            let res = steiner_resonance(params.resonance);
            for steiner in steiners.iter_mut() {
                let _ = steiner.set_params(params.cutoff, res);
            }
        }
        0 => {
            for svf in filters.iter_mut() {
                let _ = svf.set_params(params.cutoff, params.q);
            }
        }
        1 => {
            let q = cascade_q(params.q);
            for (svf, svf2) in filters.iter_mut().zip(filters2.iter_mut()) {
                let _ = svf.set_params(params.cutoff, q);
                let _ = svf2.set_params(params.cutoff, q);
            }
        }
        _ => {
            let shelf_gain_db = shelf_gain_db_from_resonance(params.resonance);
            for channel in shelves.iter_mut() {
                let _ = channel[params.shelf_index].set_params(params.cutoff, 1.0, shelf_gain_db);
            }
        }
    }
}

// Engine bank + ADAA state need distinct mut refs; packing them just to please the lint costs clarity.
#[allow(clippy::too_many_arguments)]
fn process_driven_filter_sample(
    input: f32,
    params: DrivenFilterParams,
    svf: &mut StateVariableFilter,
    svf2: &mut StateVariableFilter,
    ladder: &mut MoogLadder,
    steiner: &mut SteinerParkerFilter,
    shelves: &mut [BiquadFilter; 3],
    adaa: &mut FilterAdaaState,
) -> f32 {
    // Caller sanitizes input at the mix edge; trust finite on the hot path.
    let pre = if params.tanh_on {
        soft_clip_tanh_adaa(input, params.drive, &mut adaa.drive)
    } else {
        adaa.drive = input;
        input * params.drive
    };
    match params.style {
        3 => ladder.process_sample(pre) * params.moog_makeup,
        4 => mix_steiner(steiner, pre, params.blend),
        0 => {
            let output = svf.process_sample(pre);
            mix_svf_helm(&output, pre, params.blend)
        }
        1 => {
            let first = svf.process_sample(pre);
            let mixed = mix_svf_helm(&first, pre, params.blend);
            let middle = soft_clip_tanh_adaa(mixed, 1.0, &mut adaa.cascade);
            let second = svf2.process_sample(middle);
            mix_svf_helm(&second, middle, params.blend)
        }
        _ => shelves[params.shelf_index].process_sample(pre),
    }
}

fn rebuild_user_routes(params: &HelmiraParams, routes: &mut ModRouteTable<64>) {
    routes.clear();
    for slot in 0..USER_ROUTE_COUNT {
        let id = 54 + slot * 3;
        let (Some(src), Some(dst), Some(amount)) = (
            params.get_plain(id),
            params.get_plain(id + 1),
            params.get_plain(id + 2),
        ) else {
            continue;
        };
        if !amount.is_finite() || amount == 0.0 {
            continue;
        }
        let src = src.round();
        let dst = dst.round();
        if !src.is_finite() || !(0.0..=13.0).contains(&src) {
            continue;
        }
        if !dst.is_finite() || !(0.0..=f64::from(D_MAX)).contains(&dst) {
            continue;
        }
        #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
        let (src, dst) = (src as u16, dst as u16);
        let scale = if params.legacy_modulation.load(Ordering::Relaxed)
            && matches!(dst, 45 | 57 | 60 | 65)
        {
            20.0
        } else {
            route_scale(dst)
        };
        #[allow(clippy::cast_possible_truncation)]
        let amount = amount.clamp(-1.0, 1.0) as f32;
        let _ = routes.add(ModRoute::new_scaled(src, dst, amount, scale));
    }
}

pub(crate) fn route_scale(dst: u16) -> f32 {
    match dst {
        DST_PITCH => 12.0,
        // Full control spans, in the destination's modulation domain.
        DST_FIL_CUTOFF => 99.0,
        DST_CROSS_MOD => 0.5,
        DST_OSC1_TRANSPOSE | DST_OSC2_TRANSPOSE => 96.0,
        DST_FEEDBACK | DST_OSC1_TUNE | DST_OSC2_TUNE => 2.0,
        13 => 1.0,  // resonance 0..1
        14 => 2.0,  // filter blend 0..2
        15 => 32.0, // filter drive -12..20 dB
        16 => 2.0,
        17 => 256.0,
        18..=19 | 21..=23 | 25..=27 | 29 => 4.0,
        20 | 24 | 28 => 1.0,
        30..=31 => 12.0,
        32 => 10.0,
        33 => 1.0,
        34 | 36 => 14.0,
        35 | 37 => 100.0,
        38..=41 => 1.0,
        42 => 48.0,
        43 => 2.0,
        44 => 2.0,
        45 => 13.0,
        46 => 12.0,
        47..=48 => 1.0,
        49 => 7.0,
        50 => 11.0,
        51 => 1.0,
        52 => 2.0,
        53 => 48.0,
        54 => 8.0,
        55 => 1.0,
        56 => 2.0,
        57 => 13.0,
        58 => 12.0,
        59 => 2.0,
        60 => 13.0,
        61 => 12.0,
        62 => 2.0,
        63 => 1.0,
        64 => 19.99,
        65 => 13.0,
        66 => 1.0,
        67 => 31.0,
        68 => 60.0,
        69 | 71 => 1.0,
        70 => 2.0,
        72 => 7.0,
        73 => 2.0,
        74..=77 => 1.0,
        78 => 100.0,
        79 | 81 => 1.0,
        80 => 5.0,
        82 => 3.0,
        83 => 4.0,
        84 => 2.0,
        85 => 300.0,
        _ => 1.0,
    }
}

#[derive(Clone, Copy, Default)]
struct RouteDelta {
    dst: u16,
    amount: f32,
}

#[derive(Default)]
struct SparseModAccum {
    routes: [RouteDelta; MAX_POLY_ROUTE_DELTAS],
    len: usize,
}

impl SparseModAccum {
    fn amount(&self, dst: u16) -> f32 {
        self.routes[..self.len]
            .iter()
            .filter(|route| route.dst == dst)
            .map(|route| route.amount)
            .sum()
    }
}

fn accumulate_poly_routes(routes: &ModRouteTable<64>, src_values: &[f32; 14]) -> SparseModAccum {
    accumulate_routes_in_range(routes, src_values, 0, 54)
}

fn accumulate_mono_routes(routes: &ModRouteTable<64>, src_values: &[f32; 14]) -> SparseModAccum {
    accumulate_routes_in_range(routes, src_values, 55, D_MAX)
}

fn accumulate_routes_in_range(
    routes: &ModRouteTable<64>,
    src_values: &[f32; 14],
    first_dst: u16,
    last_dst: u16,
) -> SparseModAccum {
    let mut out = SparseModAccum {
        routes: [RouteDelta::default(); MAX_POLY_ROUTE_DELTAS],
        len: 0,
    };
    for route in routes.routes() {
        if !route.enabled || !route.depth.is_finite() || !route.scale.is_finite() {
            continue;
        }
        let src = usize::from(route.src);
        if src >= src_values.len() || !(first_dst..=last_dst).contains(&route.dst) {
            continue;
        }
        let source = src_values[src];
        if !source.is_finite() {
            continue;
        }
        let contribution = source * route.depth * route.scale;
        if contribution.is_finite() && out.len < MAX_POLY_ROUTE_DELTAS {
            out.routes[out.len] = RouteDelta {
                dst: route.dst,
                amount: contribution,
            };
            out.len += 1;
        }
    }
    out
}

fn routes_fingerprint(params: &HelmiraParams) -> u64 {
    let mut hash =
        0xcbf2_9ce4_8422_2325u64 ^ u64::from(params.legacy_modulation.load(Ordering::Relaxed));
    for id in 54..=101 {
        hash ^= u64::from(id);
        hash = hash.wrapping_mul(0x0000_0100_0000_01B3);
        for byte in params
            .get_plain(id)
            .unwrap_or_default()
            .to_bits()
            .to_le_bytes()
        {
            hash ^= u64::from(byte);
            hash = hash.wrapping_mul(0x0000_0100_0000_01B3);
        }
    }
    hash
}

struct FeedbackDelay {
    buf: Box<[f32; FEEDBACK_DELAY_LEN]>,
    offset: usize,
}

impl FeedbackDelay {
    fn new() -> Self {
        Self {
            buf: Box::new([0.0; FEEDBACK_DELAY_LEN]),
            offset: 0,
        }
    }

    fn clear(&mut self) {
        self.buf.fill(0.0);
        self.offset = 0;
    }

    fn tick(&mut self, audio: f32, period: f32, amount: f32) -> f32 {
        // shortcut: AURA CombFilter uses different get(N) indexing and clamps to ±0.999; upgrade only if it gains Helm semantics.
        let audio = if audio.is_finite() { audio } else { 0.0 };
        if !amount.is_finite() || amount == 0.0 {
            self.push(audio);
            return audio;
        }

        let amount = amount.clamp(-1.0, 1.0);
        let past = if period.is_finite() {
            period.clamp(1.0, MAX_FEEDBACK_SAMPLES)
        } else {
            1.0
        };
        let delayed = self.get(past);
        let value = audio + delayed * amount;
        let value = if value.is_finite() { value } else { 0.0 };
        self.push(value);
        value
    }

    fn get(&self, past: f32) -> f32 {
        let index = (past as usize).max(1);
        let frac = past - index as f32;
        let from = self.get_index(index - 1);
        let to = self.get_index(index);
        from + (to - from) * frac
    }

    fn get_index(&self, index: usize) -> f32 {
        self.buf[self.offset.wrapping_sub(index) & (FEEDBACK_DELAY_LEN - 1)]
    }

    fn push(&mut self, sample: f32) {
        self.offset = (self.offset + 1) & (FEEDBACK_DELAY_LEN - 1);
        self.buf[self.offset] = sample;
    }
}

struct StutterState {
    buf: Box<[f32]>,
    offset: usize,
    memory_len: usize,
    resample_countdown: usize,
    resampling: bool,
}

impl StutterState {
    fn new() -> Self {
        Self {
            buf: vec![0.0; STUTTER_MAX_SAMPLES].into_boxed_slice(),
            offset: 0,
            memory_len: 0,
            resample_countdown: 0,
            resampling: true,
        }
    }

    fn clear(&mut self) {
        // Only the current capture below memory_len can be read. Invalidate it
        // without clearing 48k samples on every note event.
        self.offset = 0;
        self.memory_len = 0;
        self.resample_countdown = 0;
        self.resampling = true;
    }

    fn process_sample(
        &mut self,
        input: f32,
        stutter_hz: f32,
        resample_hz: f32,
        softness: f32,
        sample_rate: f32,
    ) -> f32 {
        let sample_rate = if sample_rate.is_finite() && sample_rate > 2.1 {
            sample_rate
        } else {
            FALLBACK_SR
        };
        let period_samples = |hz: f32| {
            let hz = if hz.is_finite() && hz > 0.0 { hz } else { 1.0 };
            let samples = (sample_rate / hz).clamp(1.0, STUTTER_MAX_SAMPLES_F);
            #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
            {
                samples.round() as usize
            }
        };
        let stutter_period = period_samples(stutter_hz).min(period_samples(resample_hz));
        let resample_period = period_samples(resample_hz);
        if self.resample_countdown == 0 {
            self.offset = 0;
            self.memory_len = 0;
            self.resampling = true;
            self.resample_countdown = resample_period;
        }

        let input = if input.is_finite() { input } else { 0.0 };
        let output = if self.resampling {
            self.buf[self.offset] = input;
            self.offset += 1;
            self.memory_len = self.offset;
            let output = input * stutter_window(self.memory_len - 1, stutter_period, softness);
            if self.offset >= stutter_period {
                self.offset = 0;
                self.resampling = false;
            }
            output
        } else if self.memory_len > 0 {
            let index = self.memory_len - 1 - (self.offset % self.memory_len);
            let output = self.buf[index] * stutter_window(self.offset, self.memory_len, softness);
            self.offset = (self.offset + 1) % self.memory_len;
            output
        } else {
            input
        };
        self.resample_countdown -= 1;
        if output.is_finite() { output } else { 0.0 }
    }
}

fn stutter_window(offset: usize, period: usize, softness: f32) -> f32 {
    let softness = if softness.is_finite() {
        softness.clamp(0.0, 1.0)
    } else {
        0.2
    };
    if softness == 0.0 || period <= 1 {
        return 1.0;
    }
    let fade = (period as f32 * softness * 0.5).max(1.0);
    let from_start = offset as f32;
    let from_end = (period.saturating_sub(1).saturating_sub(offset)) as f32;
    let edge = from_start.min(from_end);
    if edge >= fade {
        1.0
    } else {
        0.5 - 0.5 * (std::f32::consts::PI * (edge / fade).clamp(0.0, 1.0)).cos()
    }
}

struct Voice {
    osc1: Oscillator,
    osc2: Oscillator,
    osc1_extra: [Oscillator; MAX_UNISON - 1],
    osc2_extra: [Oscillator; MAX_UNISON - 1],
    xmod1: f32,
    xmod2: f32,
    feedback: FeedbackDelay,
    sub: Oscillator,
    noise: [Oscillator; 3],
    env: Adsr,
    env_shape: EnvShapeTrack,
    mod_env: Adsr,
    mod_env_shape: EnvShapeTrack,
    fil_env: Adsr,
    fil_env_shape: EnvShapeTrack,
    filter: [StateVariableFilter; 2],
    filter2: [StateVariableFilter; 2],
    ladder: [MoogLadder; 2],
    steiner: [SteinerParkerFilter; 2],
    shelves: [[BiquadFilter; 3]; 2],
    /// ADAA x[n-1] for Drive/Tanh + cascade interstage (L/R).
    filter_adaa: [FilterAdaaState; 2],
    filter_cache: FilterCoeffCache,
    /// Cached quantized brightness_n for filter-off shelf (NaN = invalid).
    brightness_shelf_n: f32,
    stutter: [StutterState; 2],
    formant_filters: [[BiquadFilter; 3]; 2],
    formant_amps: [f32; 3],
    formant_cache: FormantCache,
    poly_lfo: Lfo,
    poly_lfo_cache: LfoCache,
    poly_lfo_amp_mod: f32,
    poly_lfo_freq_mod: f32,
    poly_lfo_wave_mod: f32,
    note_random: f32,
    note_id: i32,
    key: i16,
    port_index: i16,
    channel: i16,
    host_tuning_st: f32,
    ump_pb_st: f32,
    glide_note: f32,
    assigned: bool,
    gated: bool,
    age: u64,
    sustained: bool,
    volume: f32,
    pan: f32,
    tuning: f32,
    pressure: f32,
    /// Vibrato depth in semitones (CLAP 0..1 → 0..2 st peak). LFO is voice.vibrato_phase.
    vibrato: f32,
    vibrato_phase: f32,
    brightness: f32,
    expression: f32,
    velocity: f32,
    arp_owned: bool,
    // Also retained by a direct release tail after its input transfers to ARP.
    arp_source_key: i16,
    // ARP input ownership emits the host End for generated/delegated voices.
    host_note_end: bool,
    pn_amp_mod: f32,
    pn_pitch_mod: f32,
    pn_cutoff_mod: f32,
    pn_osc1_vol_mod: f32,
    pn_osc2_vol_mod: f32,
    pn_fil_env_depth_mod: f32,
    pn_res_mod: f32,
    pn_drive_mod: f32,
    pn_blend_mod: f32,
    pn_poly_lfo_amp_mod: f32,
    pn_poly_lfo_freq_mod: f32,
}

impl Voice {
    fn new(sample_rate: f32, slot: usize) -> Self {
        let (formant_filters, formant_amps) = make_formant_filters(sample_rate);
        Self {
            osc1: make_osc(sample_rate),
            osc2: make_osc(sample_rate),
            osc1_extra: std::array::from_fn(|_| make_osc(sample_rate)),
            osc2_extra: std::array::from_fn(|_| make_osc(sample_rate)),
            xmod1: 0.0,
            xmod2: 0.0,
            feedback: FeedbackDelay::new(),
            sub: make_osc(sample_rate),
            noise: make_noises(sample_rate, noise_base_seed(slot)),
            env: make_env(sample_rate),
            env_shape: EnvShapeTrack::default(),
            mod_env: make_env(sample_rate),
            mod_env_shape: EnvShapeTrack::default(),
            fil_env: make_env(sample_rate),
            fil_env_shape: EnvShapeTrack::default(),
            filter: std::array::from_fn(|_| make_filter(sample_rate)),
            filter2: std::array::from_fn(|_| make_filter(sample_rate)),
            ladder: std::array::from_fn(|_| make_ladder(sample_rate)),
            steiner: std::array::from_fn(|_| make_steiner(sample_rate)),
            shelves: std::array::from_fn(|_| {
                [
                    make_shelf_type(FilterType::LowShelf, sample_rate),
                    make_shelf_type(FilterType::Peak, sample_rate),
                    make_shelf_type(FilterType::HighShelf, sample_rate),
                ]
            }),
            filter_adaa: [FilterAdaaState::default(); 2],
            filter_cache: FilterCoeffCache::default(),
            brightness_shelf_n: f32::NAN,
            stutter: std::array::from_fn(|_| StutterState::new()),
            formant_filters,
            formant_amps,
            formant_cache: FormantCache::default(),
            poly_lfo: make_poly_lfo(sample_rate),
            poly_lfo_cache: LfoCache::default(),
            poly_lfo_amp_mod: 0.0,
            poly_lfo_freq_mod: 0.0,
            poly_lfo_wave_mod: 0.0,
            note_random: 0.0,
            note_id: -1,
            key: 0,
            port_index: 0,
            channel: 0,
            host_tuning_st: 0.0,
            ump_pb_st: 0.0,
            glide_note: 0.0,
            assigned: false,
            gated: false,
            age: 0,
            sustained: false,
            volume: 1.0,
            pan: 0.0,
            tuning: 0.0,
            pressure: 1.0,
            vibrato: 0.0,
            vibrato_phase: 0.0,
            brightness: 0.0,
            expression: 1.0,
            velocity: 0.0,
            arp_owned: false,
            arp_source_key: -1,
            host_note_end: true,
            pn_amp_mod: 0.0,
            pn_pitch_mod: 0.0,
            pn_cutoff_mod: 0.0,
            pn_osc1_vol_mod: 0.0,
            pn_osc2_vol_mod: 0.0,
            pn_fil_env_depth_mod: 0.0,
            pn_res_mod: 0.0,
            pn_drive_mod: 0.0,
            pn_blend_mod: 0.0,
            pn_poly_lfo_amp_mod: 0.0,
            pn_poly_lfo_freq_mod: 0.0,
        }
    }

    fn rebuild_driven_filters(&mut self, sample_rate: f32) {
        self.filter = std::array::from_fn(|_| make_filter(sample_rate));
        self.filter2 = std::array::from_fn(|_| make_filter(sample_rate));
        self.ladder = std::array::from_fn(|_| make_ladder(sample_rate));
        self.steiner = std::array::from_fn(|_| make_steiner(sample_rate));
        self.shelves = std::array::from_fn(|_| {
            [
                make_shelf_type(FilterType::LowShelf, sample_rate),
                make_shelf_type(FilterType::Peak, sample_rate),
                make_shelf_type(FilterType::HighShelf, sample_rate),
            ]
        });
        self.filter_cache.invalidate();
        self.filter_adaa = [FilterAdaaState::default(); 2];
        self.brightness_shelf_n = f32::NAN;
    }

    fn reset_stutter_and_formant(&mut self) {
        for stutter in &mut self.stutter {
            stutter.clear();
        }
        self.formant_cache.invalidate();
        for filter in self.formant_filters.iter_mut().flatten() {
            filter.reset();
        }
    }

    fn process_stutter(
        &mut self,
        input: [f32; 2],
        stutter_hz: f32,
        resample_hz: f32,
        softness: f32,
        sample_rate: f32,
    ) -> [f32; 2] {
        std::array::from_fn(|channel| {
            self.stutter[channel].process_sample(
                input[channel],
                stutter_hz,
                resample_hz,
                softness,
                sample_rate,
            )
        })
    }

    fn process_formant(&mut self, input: [f32; 2], x: f32, y: f32, sample_rate: f32) -> [f32; 2] {
        if self.formant_cache.update(x, y) {
            for (index, params) in formant_corner_params(x, y).into_iter().enumerate() {
                let frequency = params.0.min(sample_rate * 0.49).max(0.1);
                let q = (frequency / params.1).clamp(0.1, 64.0);
                for bank in &mut self.formant_filters {
                    let _ = bank[index].set_params(frequency, q, 0.0);
                }
                // shortcut: AURA RBJ BandPass peak ≪ 1 at high Q; Helm uses
                // kGainedBandPass with ~4–24 dB per band + bank gain. √Q * makeup
                // keeps corners playable until true Helm table / gained-BP ports.
                // Measured: √Q-only left A/I corners ~0.15–0.20 dry energy.
                const FORMANT_BP_MAKEUP: f32 = 2.25;
                self.formant_amps[index] = params.2 * q.sqrt() * FORMANT_BP_MAKEUP;
            }
        }
        std::array::from_fn(|channel| {
            let mut output = 0.0;
            for (filter, amplitude) in self.formant_filters[channel]
                .iter_mut()
                .zip(self.formant_amps)
            {
                output += filter.process_sample(input[channel]) * amplitude;
            }
            if output.is_finite() { output } else { 0.0 }
        })
    }

    fn reset_expressions(&mut self) {
        self.volume = 1.0;
        self.pan = 0.0;
        self.tuning = 0.0;
        self.pressure = 1.0;
        self.vibrato = 0.0;
        self.vibrato_phase = 0.0;
        self.brightness = 0.0;
        self.expression = 1.0;
        self.host_tuning_st = 0.0;
        self.ump_pb_st = 0.0;
    }
}

fn make_osc(sample_rate: f32) -> Oscillator {
    Oscillator::from_host(Waveform::Saw, FALLBACK_HZ, sample_rate)
}

#[allow(clippy::cast_possible_truncation)]
fn noise_base_seed(slot: usize) -> u32 {
    0xA5A5u32
        .wrapping_mul((slot as u32).wrapping_add(1))
        .wrapping_add(1)
}

fn make_noises(sample_rate: f32, base: u32) -> [Oscillator; 3] {
    [
        Oscillator::from_host_with_seed(Waveform::WhiteNoise, FALLBACK_HZ, sample_rate, base),
        Oscillator::from_host_with_seed(
            Waveform::PinkNoise,
            FALLBACK_HZ,
            sample_rate,
            base ^ 0x9E37_79B9,
        ),
        Oscillator::from_host_with_seed(
            Waveform::BrownNoise,
            FALLBACK_HZ,
            sample_rate,
            base.wrapping_add(0x85EB_CA6B),
        ),
    ]
}

fn next_noise_sample(noise: &mut [Oscillator; 3], color: usize) -> f32 {
    noise[color].next_sample()
}

fn noise_color_index(value: i64) -> usize {
    match value {
        1 => 1,
        2 => 2,
        _ => 0,
    }
}

fn cross_sample(osc: &mut Oscillator, offset: f32) -> f32 {
    // Peek at modulated phase, then advance unmodulated (AURA 0.14.3 sample_offset).
    let sample = osc.sample_offset(offset);
    let _ = osc.next_sample();
    sample
}

fn next_xmod(lookup_phase: f32, amount: f32) -> f32 {
    (lookup_phase.rem_euclid(1.0) * std::f32::consts::TAU).sin() * amount * 0.5
}

fn osc_gain(stored: f32) -> f32 {
    let x = stored.clamp(0.0, 1.0);
    x * x
}

fn pitch_hz_muls(pitch: f32, pitch1: f32, pitch2: f32) -> (f32, f32, f32) {
    if pitch.abs() < 1e-12 && pitch1.abs() < 1e-12 && pitch2.abs() < 1e-12 {
        return (1.0, 1.0, 1.0);
    }
    let mul = 2.0_f32.powf(pitch / 12.0);
    let mul1 = if pitch1.to_bits() == pitch.to_bits() {
        mul
    } else {
        2.0_f32.powf(pitch1 / 12.0)
    };
    let mul2 = if pitch2.to_bits() == pitch.to_bits() {
        mul
    } else {
        2.0_f32.powf(pitch2 / 12.0)
    };
    (mul, mul1, mul2)
}

fn velocity_amp_mul(velocity: f32, track: f32) -> f32 {
    let velocity = if velocity.is_finite() {
        velocity.clamp(0.0, 1.0)
    } else {
        0.0
    };
    let track = if track.is_finite() {
        track.clamp(-1.0, 1.0)
    } else {
        0.0
    };
    if track >= 0.0 {
        1.0 + (velocity - 1.0) * track
    } else {
        1.0 - velocity * -track
    }
}

fn sanitize_velocity(velocity: f32) -> f32 {
    if velocity.is_finite() {
        velocity.clamp(0.0, 1.0)
    } else {
        0.0
    }
}

fn set_routed_frequency(osc: &mut Oscillator, frequency: f32, sample_rate: f32) -> bool {
    if !frequency.is_finite() || frequency <= 0.0 || frequency >= sample_rate * 0.5 {
        return false;
    }
    osc.set_frequency(frequency).is_ok()
}

fn make_env(sample_rate: f32) -> Adsr {
    Adsr::from_host(0.0, 0.0, 1.0, 0.0, sample_rate)
}

fn make_poly_lfo(sample_rate: f32) -> Lfo {
    let mut lfo = Lfo::new(LfoShape::Sine, 1.0, sample_rate).unwrap_or_else(|_| {
        Lfo::new(LfoShape::Sine, 1.0, FALLBACK_SR).expect("valid fallback LFO")
    });
    lfo.depth = 1.0;
    lfo
}

fn poly_lfo_shape(raw: f32) -> LfoShape {
    if !raw.is_finite() {
        return LfoShape::Sine;
    }
    match raw.round() as i32 {
        1 => LfoShape::Triangle,
        2 => LfoShape::Square,
        3 => LfoShape::SawDown,
        4 => LfoShape::SawUp,
        5 => LfoShape::Step3,
        6 => LfoShape::Step4,
        7 => LfoShape::Step8,
        8 => LfoShape::Pyramid3,
        9 => LfoShape::Pyramid5,
        10 => LfoShape::Pyramid9,
        11 => LfoShape::SampleAndHold,
        12 => LfoShape::SampleAndGlide,
        _ => LfoShape::Sine,
    }
}

fn sync_mode(raw: f32) -> u8 {
    if raw.is_finite() {
        #[allow(clippy::cast_possible_truncation)]
        {
            raw.round().clamp(0.0, 3.0) as u8
        }
    } else {
        0
    }
}

fn tempo_index(raw: f32) -> usize {
    if raw.is_finite() {
        #[allow(clippy::cast_possible_truncation)]
        {
            raw.round().clamp(0.0, 11.0) as usize
        }
    } else {
        7
    }
}

fn retrigger_mode(raw: f32) -> u8 {
    if raw.is_finite() {
        #[allow(clippy::cast_possible_truncation)]
        {
            raw.round().clamp(0.0, 2.0) as u8
        }
    } else {
        0
    }
}

fn sync_modifier(sync: u8) -> f32 {
    match sync {
        2 => 2.0 / 3.0,
        3 => 3.0 / 2.0,
        _ => 1.0,
    }
}

fn helm_beats_per_cycle(index_raw: f32, sync: f32) -> f32 {
    let beats = 1.0 / (SYNCED_FREQ_RATIOS[tempo_index(index_raw)] * sync_modifier(sync_mode(sync)));
    if beats.is_finite() && beats > 0.0 {
        beats
    } else {
        1.0
    }
}

fn helm_tempo_hz(bpm: f32, tempo_index: f32, sync: f32) -> f32 {
    let bpm = if bpm.is_finite() && bpm > 0.0 {
        bpm
    } else {
        FALLBACK_BPM
    };
    hz_from_tempo(bpm, helm_beats_per_cycle(tempo_index, sync))
}

fn helm_exp_hz(control: f32) -> f32 {
    // shortcut: exp control = 2^v until preset import measures Helm FrequencyControl.
    let control = if control.is_finite() {
        control.clamp(-32.0, 32.0)
    } else {
        0.0
    };
    control.exp2().max(f32::MIN_POSITIVE)
}

fn stutter_hz(frequency: f32, sync: f32, tempo: f32, bpm: f32) -> f32 {
    if sync_mode(sync) == 0 {
        helm_exp_hz(frequency)
    } else {
        helm_tempo_hz(bpm, tempo, sync)
    }
}

fn resample_hz(frequency: f32, sync: f32, tempo: f32, bpm: f32) -> f32 {
    stutter_hz(frequency, sync, tempo, bpm)
}

fn helm_lfo_hz(free_hz: f32, sync: f32, tempo_index: f32, bpm: f32) -> f32 {
    if sync_mode(sync) == 0 {
        if free_hz.is_finite() {
            free_hz.clamp(0.0078125, 64.0)
        } else {
            1.0
        }
    } else {
        helm_tempo_hz(bpm, tempo_index, sync)
    }
}

fn smooth_random_hz(free_hz: f32, sync: f32, tempo_index: f32, bpm: f32) -> f32 {
    if sync_mode(sync) == 0 {
        if free_hz.is_finite() {
            free_hz.clamp(0.01, 20.0)
        } else {
            1.0
        }
    } else {
        let idx = if tempo_index.is_finite() {
            tempo_index.round()
        } else {
            7.0
        };
        if idx <= 0.0 {
            0.0 // Freeze
        } else {
            helm_tempo_hz(bpm, (idx - 1.0).clamp(0.0, 11.0), sync)
        }
    }
}

#[derive(Clone, Copy)]
struct SmoothRandomClock {
    phase: f32,
    current: f32,
    target: f32,
    rng: u32,
}

impl SmoothRandomClock {
    fn new(seed: u32) -> Self {
        Self {
            phase: 0.0,
            current: 0.0,
            target: 0.0,
            rng: seed,
        }
    }

    fn tick(&mut self, hz: f32, sample_rate: f32, smooth: f32) -> f32 {
        if hz <= 0.0 {
            // Freeze: no phase advance, no RNG draw; hold current.
            return self.current;
        }
        self.phase += hz / sample_rate;
        while self.phase >= 1.0 {
            self.phase -= 1.0;
            self.target = next_trigger_random(&mut self.rng);
        }
        let smooth = smooth.clamp(0.0, 1.0);
        self.current = smooth.mul_add(self.current, (1.0 - smooth) * self.target);
        self.current
    }
}

fn bounded_lfo_hz(settings: LfoSettings, bpm: f32, sample_rate: f32) -> f32 {
    let hz = helm_lfo_hz(settings.free_hz, settings.sync, settings.tempo, bpm);
    let hz = if hz.is_finite() && hz >= 0.0 {
        hz
    } else {
        helm_lfo_hz(
            settings.free_hz,
            settings.sync,
            settings.tempo,
            FALLBACK_BPM,
        )
    };
    // AURA advances phase with one wrap subtraction; keep even sync rates below half the sample rate.
    let max_hz = (sample_rate * 0.5).max(0.01);
    if sync_mode(settings.sync) == 0 {
        hz.clamp(0.0078125, 64.0_f32.min(max_hz))
    } else {
        hz.clamp(0.0, max_hz)
    }
}

#[derive(Clone, Copy)]
struct LfoSettings {
    waveform: f32,
    free_hz: f32,
    sync: f32,
    tempo: f32,
}

#[derive(Clone, Copy)]
struct MonoLfoControls {
    settings: LfoSettings,
    retrigger: f32,
    amplitude: f32,
}

#[derive(Clone, Copy)]
struct TempoContext {
    bpm: f32,
    position_beats: Option<f64>,
}

#[derive(Default)]
struct LfoCache {
    shape: Option<LfoShape>,
    hz: f32,
}

impl LfoCache {
    fn update(&mut self, shape: LfoShape, hz: f32) -> bool {
        let changed = self.shape != Some(shape) || self.hz.to_bits() != hz.to_bits();
        self.shape = Some(shape);
        self.hz = hz;
        changed
    }
}

#[derive(Default)]
struct FilterCoeffCache {
    cutoff: f32,
    q: f32,
    drive_db: f32,
    style: usize,
    shelf: usize,
    tanh_on: bool,
    blend: f32,
    valid: bool,
}

#[derive(Clone, Copy)]
struct FilterCoeffInput {
    cutoff: f32,
    q: f32,
    drive_db: f32,
    style: usize,
    shelf: usize,
    tanh_on: bool,
    blend: f32,
}

impl FilterCoeffCache {
    fn update(&mut self, input: FilterCoeffInput) -> bool {
        let dirty = !self.valid
            || (self.cutoff - input.cutoff).abs() > 1e-4
            || (self.q - input.q).abs() > 1e-6
            || (self.drive_db - input.drive_db).abs() > 1e-4
            || self.style != input.style
            || self.shelf != input.shelf
            || self.tanh_on != input.tanh_on
            || (self.blend - input.blend).abs() > 1e-6;
        if dirty {
            self.cutoff = input.cutoff;
            self.q = input.q;
            self.drive_db = input.drive_db;
            self.style = input.style;
            self.shelf = input.shelf;
            self.tanh_on = input.tanh_on;
            self.blend = input.blend;
            self.valid = true;
        }
        dirty
    }

    fn invalidate(&mut self) {
        self.valid = false;
    }
}

#[derive(Default)]
struct FormantCache {
    x: f32,
    y: f32,
    valid: bool,
}

impl FormantCache {
    fn update(&mut self, x: f32, y: f32) -> bool {
        let dirty = !self.valid || (self.x - x).abs() > 1e-6 || (self.y - y).abs() > 1e-6;
        if dirty {
            self.x = x;
            self.y = y;
            self.valid = true;
        }
        dirty
    }

    fn invalidate(&mut self) {
        self.valid = false;
    }
}

#[derive(Clone, Copy)]
struct BlockControls {
    filter_on: bool,
    filter_style: f32,
    filter_engine: u8,
    filter_shelf: f32,
    cutoff: f32,
    resonance: f32,
    filter_blend: f32,
    filter_drive: f32,
    filter_tanh: bool,
    fil_env_depth: f32,
    keytrack: f32,
    stutter_on: bool,
    stutter_softness: f32,
    formant_on: bool,
    formant_x: f32,
    formant_y: f32,
    spread1: f32,
    spread2: f32,
    velocity_track: f32,
    poly_lfo_settings: LfoSettings,
    poly_lfo_amplitude: f32,
    mono_lfo_1: MonoLfoControls,
    mono_lfo_2: MonoLfoControls,
    smooth_random_smoothing: f32,
    smooth_random_amplitude: f32,
}

impl BlockControls {
    fn capture(params: &HelmiraParams) -> Self {
        Self {
            filter_on: params.filter_on.value() >= 0.5,
            filter_style: params.filter_style.value(),
            filter_engine: engine_index(params.filter_engine.value()),
            filter_shelf: params.filter_shelf.value(),
            cutoff: params.cutoff.value(),
            resonance: params.resonance.value(),
            filter_blend: params.filter_blend.value(),
            filter_drive: params.filter_drive.value(),
            filter_tanh: params.filter_tanh.value() >= 0.5,
            fil_env_depth: params.fil_env_depth.value(),
            keytrack: params.keytrack.value(),
            stutter_on: params.stutter_on.value() >= 0.5,
            stutter_softness: params.stutter_softness.value(),
            formant_on: params.formant_on.value() >= 0.5,
            formant_x: params.formant_x.value(),
            formant_y: params.formant_y.value(),
            spread1: params.osc_1_unison_spread.value(),
            spread2: params.osc_2_unison_spread.value(),
            velocity_track: params.velocity_track.value(),
            poly_lfo_settings: poly_lfo_settings(params),
            poly_lfo_amplitude: params.poly_lfo_amplitude.value(),
            mono_lfo_1: MonoLfoControls {
                settings: mono_lfo_settings(params, true).0,
                retrigger: params.mono_lfo_1_retrigger.value(),
                amplitude: params.mono_lfo_1_amplitude.value(),
            },
            mono_lfo_2: MonoLfoControls {
                settings: mono_lfo_settings(params, false).0,
                retrigger: params.mono_lfo_2_retrigger.value(),
                amplitude: params.mono_lfo_2_amplitude.value(),
            },
            smooth_random_smoothing: params.smooth_random_smoothing.value(),
            smooth_random_amplitude: params.smooth_random_amplitude.value(),
        }
    }
}

/// Smooth base automation once per output frame, before applying musical modulation.
struct ControlSmoothing {
    values: [ParamSmoother; 6],
    initialized: bool,
}

impl ControlSmoothing {
    fn new(sample_rate: f32) -> Self {
        Self {
            values: std::array::from_fn(|_| ParamSmoother::new(0.005, sample_rate, 0.0)),
            initialized: false,
        }
    }

    fn next(&mut self, mut controls: BlockControls) -> BlockControls {
        let fields = [
            &mut controls.cutoff,
            &mut controls.resonance,
            &mut controls.filter_drive,
            &mut controls.filter_blend,
            &mut controls.spread1,
            &mut controls.spread2,
        ];
        for (smoother, field) in self.values.iter_mut().zip(fields) {
            smoother.set_target(*field);
            if !self.initialized || smoother.is_settled() {
                smoother.snap();
            }
            let previous = smoother.current();
            let next = smoother.next_value();
            // shortcut: AURA EMA can stall outside is_settled() at f32 precision;
            // remove when ParamSmoother guarantees exact convergence at numeric rest.
            if next == previous {
                smoother.snap();
            }
            *field = smoother.current();
        }
        self.initialized = true;
        controls
    }
}

fn apply_lfo(
    lfo: &mut Lfo,
    cache: &mut LfoCache,
    settings: LfoSettings,
    bpm: f32,
    sample_rate: f32,
) {
    let shape = poly_lfo_shape(settings.waveform);
    let hz = bounded_lfo_hz(settings, bpm, sample_rate);
    if cache.shape != Some(shape) {
        lfo.set_shape(shape);
    }
    if cache.hz.to_bits() != hz.to_bits() || cache.shape.is_none() {
        let _ = lfo.set_frequency(hz);
    }
    let _ = cache.update(shape, hz);
    lfo.depth = 1.0;
}

fn poly_lfo_settings(params: &HelmiraParams) -> LfoSettings {
    LfoSettings {
        waveform: params.poly_lfo_waveform.value(),
        free_hz: params.poly_lfo_frequency.value(),
        sync: params.poly_lfo_sync.value(),
        tempo: params.poly_lfo_tempo.value(),
    }
}

fn mono_lfo_settings(params: &HelmiraParams, first: bool) -> (LfoSettings, f32, f32) {
    if first {
        (
            LfoSettings {
                waveform: params.mono_lfo_1_waveform.value(),
                free_hz: params.mono_lfo_1_frequency.value(),
                sync: params.mono_lfo_1_sync.value(),
                tempo: params.mono_lfo_1_tempo.value(),
            },
            params.mono_lfo_1_retrigger.value(),
            params.mono_lfo_1_amplitude.value(),
        )
    } else {
        (
            LfoSettings {
                waveform: params.mono_lfo_2_waveform.value(),
                free_hz: params.mono_lfo_2_frequency.value(),
                sync: params.mono_lfo_2_sync.value(),
                tempo: params.mono_lfo_2_tempo.value(),
            },
            params.mono_lfo_2_retrigger.value(),
            params.mono_lfo_2_amplitude.value(),
        )
    }
}

fn tick_mono_lfo(
    lfo: &mut Lfo,
    cache: &mut LfoCache,
    controls: MonoLfoControls,
    clock: TempoContext,
    sr: f32,
    sample_index: usize,
) -> f32 {
    apply_lfo(lfo, cache, controls.settings, clock.bpm, sr);
    if retrigger_mode(controls.retrigger) == 2
        && let Some(position_beats) = clock.position_beats
    {
        #[allow(clippy::cast_precision_loss)]
        if sync_mode(controls.settings.sync) == 0 {
            // Freerun lock: phase from wall time × free Hz, not the tempo dial.
            let free_hz = if controls.settings.free_hz.is_finite() {
                f64::from(controls.settings.free_hz.clamp(0.0078125, 64.0))
            } else {
                1.0
            };
            let seconds =
                position_beats * 60.0 / f64::from(clock.bpm) + sample_index as f64 / f64::from(sr);
            lfo.set_phase((seconds * free_hz).rem_euclid(1.0) as f32);
        } else {
            let sample_position = position_beats
                + sample_index as f64 * f64::from(clock.bpm) / (60.0 * f64::from(sr));
            let beats_per_cycle = f64::from(helm_beats_per_cycle(
                controls.settings.tempo,
                controls.settings.sync,
            ));
            lfo.set_phase(phase_from_beats(sample_position, beats_per_cycle));
        }
    }
    lfo.next_value() * finite_lfo_amp(controls.amplitude)
}

fn finite_lfo_amp(raw: f32) -> f32 {
    if raw.is_finite() {
        raw.clamp(-1.0, 1.0)
    } else {
        0.0
    }
}

fn finite_mod(raw: f32) -> f32 {
    if raw.is_finite() { raw } else { 0.0 }
}

pub(crate) fn ump_pb_raw_to_st(raw: u32) -> f32 {
    let centered = i64::from(raw) - 0x8000_0000_i64;
    let semitones = centered as f64 / 2_147_483_648.0 * 48.0;
    #[allow(clippy::cast_possible_truncation)]
    finite_mod(semitones as f32)
}

fn step_value(params: &HelmiraParams, index: usize) -> f32 {
    let value = match index {
        0 => params.step_seq_00.value(),
        1 => params.step_seq_01.value(),
        2 => params.step_seq_02.value(),
        3 => params.step_seq_03.value(),
        4 => params.step_seq_04.value(),
        5 => params.step_seq_05.value(),
        6 => params.step_seq_06.value(),
        7 => params.step_seq_07.value(),
        8 => params.step_seq_08.value(),
        9 => params.step_seq_09.value(),
        10 => params.step_seq_10.value(),
        11 => params.step_seq_11.value(),
        12 => params.step_seq_12.value(),
        13 => params.step_seq_13.value(),
        14 => params.step_seq_14.value(),
        15 => params.step_seq_15.value(),
        16 => params.step_seq_16.value(),
        17 => params.step_seq_17.value(),
        18 => params.step_seq_18.value(),
        19 => params.step_seq_19.value(),
        20 => params.step_seq_20.value(),
        21 => params.step_seq_21.value(),
        22 => params.step_seq_22.value(),
        23 => params.step_seq_23.value(),
        24 => params.step_seq_24.value(),
        25 => params.step_seq_25.value(),
        26 => params.step_seq_26.value(),
        27 => params.step_seq_27.value(),
        28 => params.step_seq_28.value(),
        29 => params.step_seq_29.value(),
        30 => params.step_seq_30.value(),
        31 => params.step_seq_31.value(),
        _ => 0.0,
    };
    if value.is_finite() {
        value.clamp(-1.0, 1.0)
    } else {
        0.0
    }
}

/// Play Mode 0/1/2 → Forward / Backward / Pendulum bounce. Other values → Forward.
fn play_mode(raw: f32) -> u8 {
    if !raw.is_finite() {
        return 0;
    }
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
    let m = raw.round().clamp(0.0, 2.0) as u8;
    m
}

/// Rule 2: monotonic step count `n` → display index. Shared free-run + playhead.
/// Pendulum bounce: ends once per direction (`cycle = 2*(N-1)`; N==1 → always 0).
fn index_from_step_count(n: i64, mode: u8, num_steps: u32) -> u32 {
    let n_steps = num_steps.max(1);
    let n_i = i64::from(n_steps);
    match mode {
        1 => {
            // Backward: (N-1) - (n % N)
            let r = n.rem_euclid(n_i);
            #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
            {
                (n_i - 1 - r) as u32
            }
        }
        2 => {
            if n_steps <= 1 {
                return 0;
            }
            let cycle = i64::from(2 * (n_steps - 1));
            let p = n.rem_euclid(cycle);
            if p < n_i {
                #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
                {
                    p as u32
                }
            } else {
                #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
                {
                    (cycle - p) as u32
                }
            }
        }
        _ => {
            // Forward
            let r = n.rem_euclid(n_i);
            #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
            {
                r as u32
            }
        }
    }
}

fn advance_step_phase(step_count: &mut i64, step_offset: &mut f64, rate: f32, sr: f32) {
    // Keep per-sample wrap work bounded even for extreme host sample rates.
    let total = *step_offset + f64::from(rate) / f64::from(sr);
    if !total.is_finite() {
        *step_offset = 0.0;
        return;
    }
    // Cap wraps per sample so a bogus rate/sr pair cannot soft-lock audio.
    #[allow(clippy::cast_possible_truncation)]
    let wraps = total.floor().clamp(-1_048_576.0, 1_048_576.0) as i64;
    *step_count = step_count.saturating_add(wraps);
    *step_offset = total - total.floor();
}

#[allow(clippy::too_many_arguments)]
fn tick_step_seq(
    step_count: &mut i64,
    step_index: &mut u32,
    step_offset: &mut f64,
    step_smooth_y: &mut f32,
    params: &HelmiraParams,
    clock: TempoContext,
    sr: f32,
    sample_index: usize,
    frequency_mod: f32,
    smoothing_mod: f32,
    num_steps_mod: f32,
) -> f32 {
    let steps = params.step_seq_num_steps.value() + num_steps_mod;
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
    let num_steps = if steps.is_finite() {
        steps.round().clamp(1.0, 32.0) as u32
    } else {
        8
    };
    let mode = play_mode(params.step_seq_play_mode.value());
    let sync = params.step_seq_sync.value();
    let tempo = params.step_seq_tempo.value();
    let rate = bounded_lfo_hz(
        LfoSettings {
            waveform: 0.0,
            free_hz: routed_rate(params, params.step_seq_rate.value(), frequency_mod).max(0.01),
            sync,
            tempo,
        },
        clock.bpm,
        sr,
    );
    let mut playhead_locked = false;
    if retrigger_mode(params.step_seq_retrigger.value()) == 2
        && let Some(position_beats) = clock.position_beats.filter(|beats| beats.is_finite())
    {
        #[allow(clippy::cast_precision_loss, clippy::cast_possible_truncation)]
        let total_steps = if sync_mode(sync) == 0 {
            let seconds =
                position_beats * 60.0 / f64::from(clock.bpm) + sample_index as f64 / f64::from(sr);
            seconds * f64::from(rate)
        } else {
            let sample_position = position_beats
                + sample_index as f64 * f64::from(clock.bpm) / (60.0 * f64::from(sr));
            sample_position / f64::from(helm_beats_per_cycle(tempo, sync))
        };
        if total_steps.is_finite() {
            // Keep absolute step count (Rule 2); do NOT fold % N here — modes need full n.
            *step_count = total_steps.floor() as i64;
            *step_offset = total_steps - total_steps.floor();
            playhead_locked = true;
        }
    }
    if !playhead_locked {
        advance_step_phase(step_count, step_offset, rate, sr);
    }

    *step_index = index_from_step_count(*step_count, mode, num_steps);
    let target = step_value(params, *step_index as usize);
    let smooth = params.step_seq_smooth.value() + smoothing_mod;
    if !smooth.is_finite() || smooth <= 0.0 {
        *step_smooth_y = target;
    } else {
        let half_life = smooth.clamp(0.000_001, 0.5);
        let coefficient = 0.5_f32.powf(1.0 / (half_life * sr));
        *step_smooth_y = coefficient.mul_add(*step_smooth_y, (1.0 - coefficient) * target);
    }
    *step_smooth_y
}

fn next_trigger_random(state: &mut u32) -> f32 {
    *state ^= *state << 13;
    *state ^= *state >> 17;
    *state ^= *state << 5;
    #[allow(clippy::cast_possible_truncation)]
    let unit = (*state >> 8) as f32 / 16_777_216.0;
    unit.mul_add(2.0, -1.0)
}

fn apply_amp(params: &HelmiraParams, env: &mut Adsr) {
    env.attack_time = params.amp_attack.value().max(0.0);
    env.decay_time = params.amp_decay.value().max(0.0);
    env.sustain_level = params.amp_sustain.value().clamp(0.0, 1.0);
    env.release_time = params.amp_release.value().max(0.0);
}

fn apply_mod_env(params: &HelmiraParams, env: &mut Adsr) {
    env.attack_time = finite_time(params.mod_attack.value());
    env.decay_time = finite_time(params.mod_decay.value());
    env.sustain_level = finite_sustain(params.mod_sustain.value());
    env.release_time = finite_time(params.mod_release.value());
}

fn apply_fil_env(params: &HelmiraParams, env: &mut Adsr) {
    env.attack_time = finite_time(params.fil_attack.value());
    env.decay_time = finite_time(params.fil_decay.value());
    env.sustain_level = finite_sustain(params.fil_sustain.value());
    env.release_time = finite_time(params.fil_release.value());
}

fn amp_shapes(params: &HelmiraParams) -> StageShapes {
    StageShapes {
        attack: params.amp_attack_shape.value(),
        decay: params.amp_decay_shape.value(),
        release: params.amp_release_shape.value(),
    }
}

fn mod_shapes(params: &HelmiraParams) -> StageShapes {
    StageShapes {
        attack: params.mod_attack_shape.value(),
        decay: params.mod_decay_shape.value(),
        release: params.mod_release_shape.value(),
    }
}

fn fil_shapes(params: &HelmiraParams) -> StageShapes {
    StageShapes {
        attack: params.fil_attack_shape.value(),
        decay: params.fil_decay_shape.value(),
        release: params.fil_release_shape.value(),
    }
}

fn apply_routed_envelopes(params: &HelmiraParams, voice: &mut Voice, routes: &SparseModAccum) {
    voice.env.attack_time = routed_time(params, params.amp_attack.value(), routes.amount(18));
    voice.env.decay_time = routed_time(params, params.amp_decay.value(), routes.amount(19));
    voice.env.sustain_level = (params.amp_sustain.value() + routes.amount(20)).clamp(0.0, 1.0);
    voice.env.release_time = routed_time(params, params.amp_release.value(), routes.amount(21));

    voice.mod_env.attack_time = routed_time(params, params.mod_attack.value(), routes.amount(22));
    voice.mod_env.decay_time = routed_time(params, params.mod_decay.value(), routes.amount(23));
    voice.mod_env.sustain_level = finite_sustain(params.mod_sustain.value() + routes.amount(24));
    voice.mod_env.release_time = routed_time(params, params.mod_release.value(), routes.amount(25));

    voice.fil_env.attack_time = routed_time(params, params.fil_attack.value(), routes.amount(26));
    voice.fil_env.decay_time = routed_time(params, params.fil_decay.value(), routes.amount(27));
    voice.fil_env.sustain_level = finite_sustain(params.fil_sustain.value() + routes.amount(28));
    voice.fil_env.release_time = routed_time(params, params.fil_release.value(), routes.amount(29));
}

fn routed_time(params: &HelmiraParams, seconds: f32, amount: f32) -> f32 {
    if params.legacy_modulation.load(Ordering::Relaxed) {
        finite_time(seconds + amount)
    } else {
        modulated_time(seconds, amount)
    }
}

fn routed_rate(params: &HelmiraParams, hz: f32, amount: f32) -> f32 {
    if params.legacy_modulation.load(Ordering::Relaxed) {
        (hz + amount).clamp(0.01, 20.0)
    } else {
        modulated_rate(hz, amount)
    }
}

// Host values stay seconds/Hz; Helm modulation is added before the curve.
fn modulated_time(seconds: f32, amount: f32) -> f32 {
    (finite_time(seconds).sqrt() + amount)
        .clamp(0.0, 4.0)
        .powi(2)
}

fn modulated_rate(hz: f32, octaves: f32) -> f32 {
    (hz * octaves.exp2()).clamp(0.0078125, 64.0)
}

fn finite_time(value: f32) -> f32 {
    if value.is_finite() {
        value.max(0.0)
    } else {
        0.0
    }
}

fn finite_sustain(value: f32) -> f32 {
    if value.is_finite() {
        value.clamp(0.0, 1.0)
    } else {
        0.0
    }
}

fn polyphony_limit(params: &HelmiraParams) -> usize {
    let value = params.polyphony.value();
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
    if value.is_finite() {
        value.round().clamp(1.0, MAX_VOICES as f32) as usize
    } else {
        4
    }
}

/// Allocate a slot: retrigger a matching note, then steal oldest released/assigned at cap.
fn alloc_slot(state: &mut DspState, ev: &NoteEvent, limit: usize) -> usize {
    if ev.note_id >= 0 {
        for (idx, voice) in state.voices.iter().enumerate() {
            if voice.assigned && voice.note_id == ev.note_id {
                return idx;
            }
        }
    }
    if state.voices.iter().filter(|voice| voice.assigned).count() >= limit {
        return oldest_voice_to_steal(&state.voices).unwrap_or(0);
    }
    for (idx, voice) in state.voices.iter().enumerate() {
        if !voice.assigned {
            return idx;
        }
    }
    for (idx, voice) in state.voices.iter().enumerate() {
        if voice.assigned && !voice.gated {
            return idx;
        }
    }
    0
}

fn trim_polyphony(state: &mut DspState, limit: usize, sample_offset: u32) {
    while state.voices.iter().filter(|voice| voice.assigned).count() > limit {
        let Some(victim) = oldest_voice_to_steal(&state.voices) else {
            break;
        };
        let voice = &mut state.voices[victim];
        queue_host_note_end(voice, &mut state.pending_ends, sample_offset);
        voice.assigned = false;
        voice.gated = false;
        voice.sustained = false;
    }
}

fn oldest_voice_to_steal(voices: &[Voice; MAX_VOICES]) -> Option<usize> {
    voices
        .iter()
        .enumerate()
        .filter(|(_, voice)| voice.assigned && !voice.gated && !voice.sustained)
        .min_by_key(|(_, voice)| voice.age)
        .or_else(|| {
            voices
                .iter()
                .enumerate()
                .filter(|(_, voice)| voice.assigned && voice.sustained)
                .min_by_key(|(_, voice)| voice.age)
        })
        .or_else(|| {
            voices
                .iter()
                .enumerate()
                .filter(|(_, voice)| voice.assigned)
                .min_by_key(|(_, voice)| voice.age)
        })
        .map(|(idx, _)| idx)
}

fn retarget_legato(
    state: &mut DspState,
    ev: &NoteEvent,
    velocity: f32,
    params: &HelmiraParams,
) -> bool {
    let Some((slot, _)) = state
        .voices
        .iter()
        .enumerate()
        .filter(|(_, voice)| voice.assigned && voice.gated)
        .max_by_key(|(_, voice)| voice.age)
    else {
        return false;
    };
    let note_random = next_trigger_random(&mut state.random_state);
    state.voice_age = state.voice_age.wrapping_add(1);
    let age = state.voice_age;
    let voice = &mut state.voices[slot];
    if voice.note_id != ev.note_id {
        queue_host_note_end(voice, &mut state.pending_ends, ev.sample_offset);
    }
    voice.note_id = ev.note_id;
    voice.key = ev.key;
    voice.port_index = ev.port_index;
    voice.channel = ev.channel;
    voice.host_tuning_st = 0.0;
    voice.velocity = sanitize_velocity(velocity);
    voice.sustained = false;
    voice.reset_expressions();
    voice.pn_amp_mod = 0.0;
    voice.pn_pitch_mod = 0.0;
    voice.pn_cutoff_mod = 0.0;
    voice.pn_osc1_vol_mod = 0.0;
    voice.pn_osc2_vol_mod = 0.0;
    voice.pn_fil_env_depth_mod = 0.0;
    voice.pn_res_mod = 0.0;
    voice.pn_drive_mod = 0.0;
    voice.pn_blend_mod = 0.0;
    voice.pn_poly_lfo_amp_mod = 0.0;
    voice.pn_poly_lfo_freq_mod = 0.0;
    voice.note_random = note_random;
    voice.arp_owned = false;
    voice.arp_source_key = -1;
    voice.host_note_end = true;
    if params.portamento_type.value() < 0.5 {
        voice.glide_note = f32::from(ev.key);
    }
    voice.age = age;
    state.last_note_for_porta = f32::from(ev.key);
    true
}

fn helm_waveform(raw: f32) -> Waveform {
    if !raw.is_finite() {
        return Waveform::Saw;
    }
    match raw.round() as i32 {
        0 => Waveform::Sine,
        1 => Waveform::Triangle,
        2 => Waveform::Square,
        3 => Waveform::SawDown,
        4 => Waveform::Saw,
        5 => Waveform::Step3,
        6 => Waveform::Step4,
        7 => Waveform::Step8,
        8 => Waveform::Pyramid3,
        9 => Waveform::Pyramid5,
        10 => Waveform::Pyramid9,
        12 => Waveform::Pulse,
        _ => Waveform::Saw,
    }
}

fn apply_osc_wave(osc: &mut Oscillator, sr: f32, raw: f32) {
    let wanted = helm_waveform(raw);
    if osc.waveform() != wanted {
        let phase = osc.phase();
        let frequency = osc.frequency();
        *osc = Oscillator::from_host(wanted, frequency, sr);
        osc.set_phase(phase);
    }
    if wanted == Waveform::Pulse {
        osc.set_pulse_width(0.25);
    }
}

fn apply_osc_hz(osc: &mut Oscillator, key: i16, expr_tuning: f32, transpose: f32, tune: f32) {
    let key_u8 = u8::try_from(key.clamp(0, 127)).unwrap_or(69);
    let hz = midi_note_to_freq(key_u8) * 2f32.powf((expr_tuning + transpose.round() + tune) / 12.0);
    let _ = osc.set_frequency(hz);
}

fn portamento_run_seconds(raw: f32) -> f32 {
    // Helm stores an exponential portamento control; display scale is 12 s/octave.
    let raw = if raw.is_finite() {
        raw.clamp(-9.0, -1.0)
    } else {
        -7.0
    };
    12.0 * 2.0_f32.powf(raw)
}

fn portamento_tick(current: f32, target: f32, sample_rate: f32, run_seconds: f32) -> f32 {
    if current == target || !current.is_finite() || !target.is_finite() {
        return target;
    }
    // Helm mopo PortamentoSlope homage: linear step plus squared-residual decay.
    let increment = 0.4 / (sample_rate * run_seconds);
    let decay = 0.07 / (sample_rate * run_seconds);
    let stepped = if target <= current {
        (current - increment).clamp(target, current)
    } else {
        (current + increment).clamp(current, target)
    };
    let movement = target - stepped;
    stepped + movement * movement.abs() * decay
}

fn apply_voice_hz(voice: &mut Voice, params: &HelmiraParams) {
    if !voice.tuning.is_finite() {
        voice.tuning = 0.0;
    }
    apply_osc_hz(
        &mut voice.osc1,
        voice.key,
        voice.tuning,
        params.osc_1_transpose.value(),
        params.osc_1_tune.value(),
    );
    apply_osc_hz(
        &mut voice.osc2,
        voice.key,
        voice.tuning,
        params.osc_2_transpose.value(),
        params.osc_2_tune.value(),
    );
    apply_sub_hz(voice, params);
}

fn apply_sub_hz(voice: &mut Voice, params: &HelmiraParams) {
    let octave = params.sub_octave.value();
    let extra = if octave.is_finite() && octave.round() >= 1.0 {
        -12.0
    } else {
        0.0
    };
    apply_osc_hz(&mut voice.sub, voice.key, voice.tuning, -24.0 + extra, 0.0);
}

/// Helm `sub_shuffle` → AURA pulse-width on Square/Pulse.
///
/// Helm warps phase for every sub waveform (`FixedPointOscillator::kShuffle`).
/// AURA only exposes variable width on `Waveform::Pulse` (Square is fixed 50%).
/// When shuffle > 0 and wave is Square, switch to Pulse so the knob is audible.
/// Sine/tri/saw stay unchanged until a phase-distortion sub path exists.
fn apply_sub_shuffle(sub: &mut Oscillator, shuffle_raw: f32) {
    let shuffle = if shuffle_raw.is_finite() {
        shuffle_raw.clamp(0.0, 1.0)
    } else {
        0.0
    };
    if shuffle <= 0.001 {
        sub.set_pulse_width(0.5);
        return;
    }
    // 0 → 50% duty, 1 → ~5% (narrow pulse)
    let pw = (0.5 - 0.45 * shuffle).clamp(0.05, 0.5);
    match sub.waveform() {
        Waveform::Pulse => sub.set_pulse_width(pw),
        Waveform::Square => {
            let phase = sub.phase();
            let frequency = sub.frequency();
            let sample_rate = sub.sample_rate();
            *sub = Oscillator::from_host(Waveform::Pulse, frequency, sample_rate);
            sub.set_phase(phase);
            sub.set_pulse_width(pw);
        }
        // shortcut: other waves ignore shuffle until phase-distortion sub path
        _ => {}
    }
}

fn feedback_period(sr: f32, key: i16, expr_tuning: f32, transpose: f32, tune: f32) -> f32 {
    let key_u8 = u8::try_from(key.clamp(0, 127)).unwrap_or(69);
    let hz = midi_note_to_freq(key_u8) * 2f32.powf((expr_tuning + transpose.round() + tune) / 12.0);
    if !hz.is_finite() || hz <= 0.0 {
        1.0
    } else {
        let period = sr / hz;
        if period.is_finite() {
            period.clamp(1.0, MAX_FEEDBACK_SAMPLES)
        } else {
            1.0
        }
    }
}

fn unison_voice_count(raw: f32) -> usize {
    if !raw.is_finite() {
        return 1;
    }
    #[allow(clippy::cast_possible_truncation)]
    let rounded = raw.round() as i32;
    usize::try_from(rounded.clamp(1, MAX_UNISON as i32)).unwrap_or(1)
}

fn unison_harmonize(raw: f32) -> bool {
    raw.is_finite() && raw.round() >= 1.0
}

fn unison_detune_cents(raw: f32) -> f32 {
    if raw.is_finite() {
        raw.clamp(0.0, 100.0)
    } else {
        0.0
    }
}

fn unison_ratio(v: usize, voices: usize, detune_cents: f32, harmonize: bool) -> f32 {
    if v == 0 {
        return 1.0;
    }
    #[allow(clippy::cast_possible_truncation)]
    let amount = detune_cents * v.div_ceil(2) as f32 / voices.div_ceil(2) as f32;
    let amount = if v % 2 == 1 { -amount } else { amount };
    let harmonic = if harmonize { v as f32 } else { 0.0 };
    harmonic + 2.0_f32.powf(amount / 1200.0)
}

fn unison_scale(voices: usize) -> f32 {
    let denominator = u16::try_from((voices / 2) + 1).unwrap_or(1);
    1.0 / f32::from(denominator).sqrt()
}

fn supersaw_selected(raw: f32) -> bool {
    raw.is_finite() && raw.round() == 11.0
}

fn supersaw_ratio(voice: usize, detune_cents: f32) -> f32 {
    const POSITION: [f32; 6] = [-0.25, 0.25, -0.6, 0.6, -1.0, 1.0];
    2.0_f32.powf(POSITION[voice.min(5)] * detune_cents / 1200.0)
}

fn supersaw_pan_index(side_voice: usize) -> usize {
    if side_voice < 3 {
        side_voice
    } else {
        side_voice + 1
    }
}

/// Cache shared base spread tables across voices; only changed spread/count needs trig.
struct UnisonPanCache {
    spread: f32,
    ready: [bool; MAX_UNISON],
    tables: [[(f32, f32); MAX_UNISON]; MAX_UNISON],
}

impl UnisonPanCache {
    fn new() -> Self {
        Self {
            spread: 0.0,
            ready: [false; MAX_UNISON],
            tables: [[(0.0, 0.0); MAX_UNISON]; MAX_UNISON],
        }
    }

    fn get(&mut self, count: usize, spread: f32) -> [(f32, f32); MAX_UNISON] {
        let spread = if spread.is_finite() {
            spread.clamp(0.0, 1.0)
        } else {
            0.0
        };
        if self.spread != spread {
            self.spread = spread;
            self.ready.fill(false);
        }
        let slot = count.clamp(1, MAX_UNISON) - 1;
        if !self.ready[slot] {
            self.tables[slot] = unison_pan_table(slot + 1, spread);
            self.ready[slot] = true;
        }
        self.tables[slot]
    }
}

fn unison_pan_table(voices: usize, spread: f32) -> [(f32, f32); MAX_UNISON] {
    let mut table = [(0.0, 0.0); MAX_UNISON];
    for (index, gains) in table.iter_mut().enumerate().take(voices.min(MAX_UNISON)) {
        let pan = unison_voice_pan_gains(index, voices, spread, PanLaw::EqualPower);
        *gains = (pan.left, pan.right);
    }
    table
}

/// Map Helm's center, negative, positive lane order onto a symmetric stereo lattice.
fn unison_pan_index(lane: usize, voices: usize) -> usize {
    let center = voices.saturating_sub(1) / 2;
    if lane == 0 {
        return center;
    }
    if voices.is_multiple_of(2) && lane == voices - 1 {
        return center + 1;
    }
    if lane % 2 == 1 {
        center - lane.div_ceil(2)
    } else {
        center + lane / 2 + usize::from(voices.is_multiple_of(2))
    }
}

/// Constant-power pan, referenced to the historical unity-per-channel mono center.
#[inline]
fn apply_unison_pan(sample: f32, gain_l: f32, gain_r: f32) -> (f32, f32) {
    let scale = std::f32::consts::SQRT_2;
    (sample * gain_l * scale, sample * gain_r * scale)
}

fn supersaw_start_phase(note_random: f32, voice: usize) -> f32 {
    const PHASE_OFFSETS: [f32; 7] = [0.0, 0.17, 0.41, 0.68, 0.89, 0.29, 0.57];
    let note_phase = if note_random.is_finite() {
        ((note_random + 1.0) * 0.5).rem_euclid(1.0)
    } else {
        0.0
    };
    (note_phase + PHASE_OFFSETS[voice.min(6)]).rem_euclid(1.0)
}

fn set_supersaw_start_phases(main: &mut Oscillator, extras: &mut [Oscillator], note_random: f32) {
    main.set_phase(supersaw_start_phase(note_random, 0));
    for (index, osc) in extras.iter_mut().take(6).enumerate() {
        osc.set_phase(supersaw_start_phase(note_random, index + 1));
    }
}

fn set_unison_start_phases(extras: &mut [Oscillator], amount: f32, mut seed: u32, stride: usize) {
    let amount = if amount.is_finite() {
        amount.clamp(0.0, 1.0)
    } else {
        0.0
    };
    // Keep phases within a semicircle to avoid full-circle sine cancellation.
    // Coprime strides spread early lanes; bounded jitter leaves >= 0.3/15 cycle spacing.
    for (index, osc) in extras.iter_mut().enumerate() {
        let sector = ((index + 1) * stride) % MAX_UNISON;
        let jitter = next_trigger_random(&mut seed) * 0.2;
        osc.set_phase(0.5 * amount * (sector as f32 + jitter) / MAX_UNISON as f32);
    }
}

fn apply_voice_wave(voice: &mut Voice, params: &HelmiraParams, sr: f32) {
    apply_osc_wave(&mut voice.osc1, sr, params.osc_1_waveform.value());
    apply_osc_wave(&mut voice.osc2, sr, params.osc_2_waveform.value());
    apply_osc_wave(&mut voice.sub, sr, params.sub_waveform.value());
    apply_sub_shuffle(&mut voice.sub, params.sub_shuffle.value());
}

fn apply_unison_extras(
    extras: &mut [Oscillator; MAX_UNISON - 1],
    sample_rate: f32,
    waveform: f32,
    voices: usize,
) {
    // shortcut: AURA UnisonOscillator caps at 8 and uses 1/N without Helm harmonize or Cross-Mod; upgrade only if those semantics land.
    for osc in extras.iter_mut().take(voices.saturating_sub(1)) {
        apply_osc_wave(osc, sample_rate, waveform);
    }
}

fn start_note(
    state: &mut DspState,
    params: &HelmiraParams,
    slot: usize,
    note_id: i32,
    key: i16,
    velocity: f32,
) {
    let held_count = state
        .voices
        .iter()
        .filter(|voice| voice.assigned && voice.gated)
        .count();
    let previous_note = state.last_note_for_porta;
    let porta_type = params.portamento_type.value();
    let should_glide =
        previous_note >= 0.0 && (porta_type >= 1.5 || (porta_type >= 0.5 && held_count > 0));
    let key_note = f32::from(key);
    let glide_note = if should_glide {
        previous_note
    } else {
        key_note
    };
    state.last_note_for_porta = key_note;
    if retrigger_mode(params.mono_lfo_1_retrigger.value()) == 1 {
        state.mono_lfo_1.reset_phase();
    }
    if retrigger_mode(params.mono_lfo_2_retrigger.value()) == 1 {
        state.mono_lfo_2.reset_phase();
    }
    if retrigger_mode(params.step_seq_retrigger.value()) == 1 {
        state.step_count = 0;
        state.step_offset = 0.0;
        let num = {
            let steps = params.step_seq_num_steps.value();
            #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
            if steps.is_finite() {
                steps.round().clamp(1.0, 32.0) as u32
            } else {
                8
            }
        };
        let mode = play_mode(params.step_seq_play_mode.value());
        state.step_index = index_from_step_count(0, mode, num);
        state.step_smooth_y = step_value(params, state.step_index as usize);
    }
    let note_random = next_trigger_random(&mut state.random_state);
    state.voice_age = state.voice_age.wrapping_add(1);
    let age = state.voice_age;
    let sr = state.sr;
    let voice = &mut state.voices[slot];
    voice.note_random = note_random;
    voice.reset_expressions();
    voice.pn_amp_mod = 0.0;
    voice.pn_pitch_mod = 0.0;
    voice.pn_cutoff_mod = 0.0;
    voice.pn_osc1_vol_mod = 0.0;
    voice.pn_osc2_vol_mod = 0.0;
    voice.pn_fil_env_depth_mod = 0.0;
    voice.pn_res_mod = 0.0;
    voice.pn_drive_mod = 0.0;
    voice.pn_blend_mod = 0.0;
    voice.pn_poly_lfo_amp_mod = 0.0;
    voice.pn_poly_lfo_freq_mod = 0.0;
    voice.note_id = note_id;
    voice.key = key;
    voice.glide_note = glide_note;
    voice.velocity = sanitize_velocity(velocity);
    voice.arp_owned = false;
    voice.arp_source_key = -1;
    voice.host_note_end = true;
    voice.assigned = true;
    voice.gated = true;
    voice.age = age;
    voice.sustained = false;
    apply_voice_wave(voice, params, state.sr);
    apply_voice_hz(voice, params);
    voice.osc1.reset_phase();
    voice.osc2.reset_phase();
    for osc in voice.osc1_extra.iter_mut().chain(&mut voice.osc2_extra) {
        osc.reset_phase();
    }
    // Use a local generator so PHASE/RND never changes the modulation random stream.
    let phase_seed = if params.unison_phase_random.value() > 0.5 {
        state.random_state
    } else {
        0
    };
    if supersaw_selected(params.osc_1_waveform.value()) {
        set_supersaw_start_phases(&mut voice.osc1, &mut voice.osc1_extra, note_random);
    } else {
        set_unison_start_phases(
            &mut voice.osc1_extra,
            params.unison_phase.value(),
            phase_seed ^ 0xA341_316C,
            7,
        );
    }
    if supersaw_selected(params.osc_2_waveform.value()) {
        set_supersaw_start_phases(&mut voice.osc2, &mut voice.osc2_extra, note_random);
    } else {
        set_unison_start_phases(
            &mut voice.osc2_extra,
            params.unison_phase.value(),
            phase_seed ^ 0xC801_3EA4,
            11,
        );
    }
    voice.xmod1 = 0.0;
    voice.xmod2 = 0.0;
    voice.feedback.clear();
    for filter in &mut voice.filter {
        filter.reset();
    }
    for filter in &mut voice.filter2 {
        filter.reset();
    }
    for filter in &mut voice.ladder {
        filter.reset();
    }
    for filter in &mut voice.steiner {
        filter.reset();
    }
    voice.filter_cache.invalidate();
    voice.filter_adaa = [FilterAdaaState::default(); 2];
    voice.brightness_shelf_n = f32::NAN;
    voice.reset_stutter_and_formant();
    for shelf in voice.shelves.iter_mut().flatten() {
        shelf.reset();
    }
    voice.sub.reset_phase();
    for noise in &mut voice.noise {
        noise.reset_phase();
    }
    apply_amp(params, &mut voice.env);
    voice.env.gate_on();
    voice.env_shape = EnvShapeTrack::default();
    apply_mod_env(params, &mut voice.mod_env);
    voice.mod_env.gate_on();
    voice.mod_env_shape = EnvShapeTrack::default();
    apply_fil_env(params, &mut voice.fil_env);
    voice.fil_env.gate_on();
    voice.fil_env_shape = EnvShapeTrack::default();
    apply_lfo(
        &mut voice.poly_lfo,
        &mut voice.poly_lfo_cache,
        poly_lfo_settings(params),
        FALLBACK_BPM,
        sr,
    );
    voice.poly_lfo.reset_phase();
    voice.poly_lfo_amp_mod = 0.0;
    voice.poly_lfo_freq_mod = 0.0;
    voice.poly_lfo_wave_mod = 0.0;
}

fn release_voice(params: &HelmiraParams, voice: &mut Voice) {
    apply_amp(params, &mut voice.env);
    voice.env.gate_off();
    apply_mod_env(params, &mut voice.mod_env);
    voice.mod_env.gate_off();
    apply_fil_env(params, &mut voice.fil_env);
    voice.fil_env.gate_off();
    voice.gated = false;
    voice.sustained = false;
}

fn queue_host_note_end(voice: &Voice, out: &mut NoteBuffer, sample_offset: u32) {
    if voice.host_note_end {
        out.push(NoteEvent {
            port_index: voice.port_index,
            channel: voice.channel,
            ..NoteEvent::end(sample_offset, voice.note_id, voice.key)
        });
    }
}

fn flush_arp_input_ends(state: &mut DspState, sample_offset: u32) -> [bool; 128] {
    let mut removed_keys = [false; 128];
    while let Some(address) = state.arp.pop_ended_input() {
        state.pending_ends.push(NoteEvent {
            sample_offset,
            note_id: address.note_id,
            port_index: address.port_index,
            channel: address.channel,
            key: address.key,
            kind: NoteEventKind::End,
        });
        removed_keys[address.key as usize] = !state.arp.contains_key(address.key);
    }
    removed_keys
}

fn clear_sustain(state: &mut DspState, params: &HelmiraParams, sample_offset: u32) {
    state.sustain_pedal = false;
    state.arp.set_sustain(false);
    if state.arp_was_on && state.arp.held_count() == 0 {
        state.arp.clear();
        release_arp_voices(state, params);
    }
    flush_arp_input_ends(state, sample_offset);
    for voice in &mut state.voices {
        if voice.sustained {
            release_voice(params, voice);
        }
    }
}

fn apply_event(state: &mut DspState, params: &HelmiraParams, ev: NoteEvent) {
    match ev.kind {
        NoteEventKind::On { velocity } => {
            if !state.tuning.should_play(
                i32::from(ev.port_index),
                i32::from(ev.channel),
                i32::from(ev.key),
            ) {
                return;
            }
            let limit = polyphony_limit(params);
            trim_polyphony(state, limit, ev.sample_offset);
            #[allow(clippy::cast_possible_truncation)]
            let velocity = velocity as f32;
            if params.legato.value() >= 0.5
                && state
                    .voices
                    .iter()
                    .any(|voice| voice.assigned && voice.gated)
                && retarget_legato(state, &ev, velocity, params)
            {
                return;
            }
            let slot = alloc_slot(state, &ev, limit);
            let old = &state.voices[slot];
            if old.assigned && old.note_id != ev.note_id {
                queue_host_note_end(old, &mut state.pending_ends, ev.sample_offset);
            }
            start_note(state, params, slot, ev.note_id, ev.key, velocity);
            state.voices[slot].port_index = ev.port_index;
            state.voices[slot].channel = ev.channel;
        }
        NoteEventKind::Off { .. } => {
            for voice in &mut state.voices {
                if voice.assigned && ev.matches_voice(voice.note_id, voice.key) {
                    if state.sustain_pedal {
                        voice.gated = false;
                        voice.sustained = true;
                    } else {
                        release_voice(params, voice);
                    }
                }
            }
        }
        NoteEventKind::Choke => {
            clear_sustain(state, params, ev.sample_offset);
            for voice in &mut state.voices {
                if voice.assigned && ev.matches_voice(voice.note_id, voice.key) {
                    queue_host_note_end(voice, &mut state.pending_ends, ev.sample_offset);
                    voice.env = make_env(state.sr);
                    voice.env_shape = EnvShapeTrack::default();
                    voice.mod_env = make_env(state.sr);
                    voice.mod_env_shape = EnvShapeTrack::default();
                    voice.fil_env = make_env(state.sr);
                    voice.fil_env_shape = EnvShapeTrack::default();
                    for filter in &mut voice.filter {
                        filter.reset();
                    }
                    for filter in &mut voice.filter2 {
                        filter.reset();
                    }
                    for filter in &mut voice.ladder {
                        filter.reset();
                    }
                    for filter in &mut voice.steiner {
                        filter.reset();
                    }
                    voice.filter_cache.invalidate();
                    voice.filter_adaa = [FilterAdaaState::default(); 2];
                    voice.brightness_shelf_n = f32::NAN;
                    voice.reset_stutter_and_formant();
                    for shelf in voice.shelves.iter_mut().flatten() {
                        shelf.reset();
                    }
                    voice.poly_lfo = make_poly_lfo(state.sr);
                    voice.note_random = 0.0;
                    voice.assigned = false;
                    voice.gated = false;
                    voice.sustained = false;
                    voice.arp_owned = false;
                }
            }
        }
        NoteEventKind::End => {}
        NoteEventKind::Expression { id, value } => {
            let value_f32 = value as f32;
            for voice in &mut state.voices {
                if voice.assigned && ev.matches_voice(voice.note_id, voice.key) {
                    match id {
                        NoteExpression::Volume => voice.volume = value_f32.clamp(0.0, 4.0),
                        NoteExpression::Pan => voice.pan = value_f32.clamp(-1.0, 1.0),
                        NoteExpression::Tuning => {
                            voice.tuning = if value_f32.is_finite() {
                                value_f32
                            } else {
                                0.0
                            };
                            apply_voice_hz(voice, params);
                        }
                        NoteExpression::Pressure => voice.pressure = value_f32.clamp(0.0, 1.0),
                        NoteExpression::Vibrato => {
                            // CLAP vibrato 0..1 = depth. Peak ±2 st @ 5.5 Hz sine.
                            voice.vibrato = finite_mod(value_f32.clamp(0.0, 1.0)) * 2.0;
                        }
                        NoteExpression::Expression => {
                            voice.expression = finite_mod(value_f32.clamp(0.0, 1.0));
                        }
                        NoteExpression::Brightness => {
                            // 0..1 → 0..48 MIDI notes on cutoff / high-shelf path.
                            voice.brightness = finite_mod(value_f32.clamp(0.0, 1.0)) * 48.0;
                        }
                        NoteExpression::Other(_) => {}
                    }
                }
            }
        }
        NoteEventKind::ParamMod { param_id, amount } => {
            // shortcut: amount scales until host units measured — pitch *48 st,
            // cutoff *64 MIDI, drive *20 dB, res ~amount, amp plain delta.
            // chronological host order only; mod before matching On same block
            // is ignored until voice assigned (no two-phase reapply).
            let amount = amount as f32;
            if !amount.is_finite() {
                return;
            }
            for voice in &mut state.voices {
                if !voice.assigned || !ev.matches_voice(voice.note_id, voice.key) {
                    continue;
                }
                match param_id {
                    1 => voice.pn_amp_mod = amount,
                    6 => voice.pn_osc1_vol_mod = amount,
                    7 | 11 => voice.pn_pitch_mod = amount * 48.0,
                    10 => voice.pn_osc2_vol_mod = amount,
                    36 => voice.pn_fil_env_depth_mod = amount,
                    37 => voice.pn_poly_lfo_amp_mod = amount,
                    38 => voice.pn_poly_lfo_freq_mod = amount,
                    143 => voice.pn_cutoff_mod = amount * 64.0,
                    144 => voice.pn_res_mod = amount,
                    146 => voice.pn_blend_mod = amount * 2.0,
                    147 => voice.pn_drive_mod = amount * 20.0,
                    _ => {}
                }
            }
        }
        NoteEventKind::ParamValue { .. } => {}
    }
}

#[derive(Clone, Copy)]
struct VoiceRenderConfig {
    raw1: f32,
    raw2: f32,
    raw_sub: f32,
    raw_noise: f32,
    unison_voices1: usize,
    unison_voices2: usize,
    pan1: [(f32, f32); MAX_UNISON],
    pan2: [(f32, f32); MAX_UNISON],
    base_hz1: f32,
    base_hz2: f32,
    base_hz_sub: f32,
    base_hz1_extra: [f32; MAX_UNISON - 1],
    base_hz2_extra: [f32; MAX_UNISON - 1],
    unison_scale1: f32,
    unison_scale2: f32,
    supersaw1: bool,
    supersaw2: bool,
    supersaw_mix1: f32,
    supersaw_mix2: f32,
    cross_mod: f32,
    feedback_amount: f32,
}

struct MonoFloor {
    side_hp: BiquadFilter,
    frequency: f32,
    max_frequency: f32,
}

impl MonoFloor {
    fn new(sample_rate: f32) -> Self {
        let max_frequency = sample_rate * 0.49;
        let frequency = 120.0_f32.min(max_frequency);
        let side_hp = BiquadFilter::new(
            FilterType::HighPass,
            sample_rate,
            frequency,
            std::f32::consts::FRAC_1_SQRT_2,
        )
        .expect("valid mono floor filter");
        Self {
            side_hp,
            frequency,
            max_frequency,
        }
    }

    fn process(&mut self, left: f32, right: f32, frequency: f32) -> (f32, f32) {
        if !frequency.is_finite() || frequency <= 1.0 {
            return (left, right);
        }
        let frequency = frequency.clamp(1.0, 300.0).min(self.max_frequency);
        if self.frequency != frequency {
            let _ = self
                .side_hp
                .set_params(frequency, std::f32::consts::FRAC_1_SQRT_2, 0.0);
            self.frequency = frequency;
        }
        let mid = (left + right) * 0.5;
        let side = self.side_hp.process_sample((left - right) * 0.5);
        (mid + side, mid - side)
    }
}

pub struct DspState {
    control_smoothing: ControlSmoothing,
    pan_cache: [UnisonPanCache; 2],
    voices: [Voice; MAX_VOICES],
    mono_lfo_1: Lfo,
    mono_lfo_2: Lfo,
    mono_lfo_1_cache: LfoCache,
    mono_lfo_2_cache: LfoCache,
    smooth_random: SmoothRandomClock,
    random_state: u32,
    /// Monotonic free-run / playhead step counter (Rule 2). Display index is mapped.
    step_count: i64,
    step_offset: f64,
    /// Mapped display index 0..num_steps-1 after Play Mode.
    step_index: u32,
    step_smooth_y: f32,
    // Rebuilt from automated CLAP route parameters once per render range.
    mod_routes: ModRouteTable<64>,
    mono_routes: SparseModAccum,
    last_routes_fp: u64,
    #[cfg(test)]
    rebuild_count: u32,
    pending_ends: NoteBuffer,
    inbound: NoteBuffer,
    delay_l: DelayLine,
    delay_r: DelayLine,
    delay_damp_l: f32,
    delay_damp_r: f32,
    delay_smoother: DelaySmoother,
    dc_l: DcBlocker,
    dc_r: DcBlocker,
    reverb: BusReverb,
    reverb_pre_delay: DelayLine,
    reverb_pre_delay_r: DelayLine,
    mono_floor: MonoFloor,
    arp: ArpEngine,
    arp_rng: u32,
    arp_was_on: bool,
    arp_active_note_id: i32,
    arp_active_key: i16,
    voice_age: u64,
    last_note_for_porta: f32,
    pub(crate) pitch_wheel: f32,
    pub(crate) mod_wheel: f32,
    pub(crate) aftertouch: f32,
    pub(crate) tuning_gen: u64,
    tuning: Tuning,
    sustain_pedal: bool,
    pub(crate) delay_on_cached: bool,
    pub(crate) reverb_on_cached: bool,
    sr: f32,
    scope_phase: usize,
    mod_source_display: [f32; 14],
}

impl DspState {
    pub fn new(sample_rate: f64) -> Self {
        Self::new_reverb(sample_rate, 0.5, 0.9, 0.5)
    }

    pub fn new_with_params(sample_rate: f64, params: &HelmiraParams) -> Self {
        Self::new_reverb(
            sample_rate,
            params.reverb_damping.value(),
            params.reverb_feedback.value(),
            params.reverb_size.value(),
        )
    }

    fn new_reverb(sample_rate: f64, damping: f32, feedback: f32, size: f32) -> Self {
        let sr = sanitize_sr(sample_rate);
        let mut pending_ends = NoteBuffer::new();
        pending_ends.reserve(MAX_VOICES);
        let mut inbound = NoteBuffer::new();
        // Match AURA's maximum input-event budget; MIDI conversion must never grow on audio.
        inbound.set_limit(8192);
        let voices = std::array::from_fn(|slot| Voice::new(sr, slot));
        Self {
            control_smoothing: ControlSmoothing::new(sr),
            pan_cache: std::array::from_fn(|_| UnisonPanCache::new()),
            voices,
            mono_lfo_1: make_poly_lfo(sr),
            mono_lfo_2: make_poly_lfo(sr),
            mono_lfo_1_cache: LfoCache::default(),
            mono_lfo_2_cache: LfoCache::default(),
            smooth_random: SmoothRandomClock::new(0x6d2b_79f5),
            random_state: 0x1a2b_3c4d,
            step_count: 0,
            step_offset: 0.0,
            step_index: 0,
            step_smooth_y: 0.0,
            mod_routes: ModRouteTable::new(),
            mono_routes: SparseModAccum::default(),
            last_routes_fp: u64::MAX,
            #[cfg(test)]
            rebuild_count: 0,
            pending_ends,
            inbound,
            delay_l: DelayLine::new(MAX_DELAY_SAMPLES),
            delay_r: DelayLine::new(MAX_DELAY_SAMPLES),
            delay_damp_l: 0.0,
            delay_damp_r: 0.0,
            delay_smoother: DelaySmoother::default(),
            dc_l: DcBlocker::new(),
            dc_r: DcBlocker::new(),
            reverb: make_reverb(sr, damping, feedback, size),
            reverb_pre_delay: DelayLine::new(MAX_PRE_DELAY_SAMPLES),
            reverb_pre_delay_r: DelayLine::new(MAX_PRE_DELAY_SAMPLES),
            mono_floor: MonoFloor::new(sr),
            arp: ArpEngine::new(),
            arp_rng: 0x4a7f_31d2,
            arp_was_on: false,
            arp_active_note_id: -1,
            arp_active_key: 0,
            voice_age: 0,
            last_note_for_porta: -1.0,
            pitch_wheel: 0.0,
            mod_wheel: 0.0,
            aftertouch: 0.0,
            tuning_gen: 0,
            tuning: Tuning::disabled(),
            sustain_pedal: false,
            delay_on_cached: false,
            reverb_on_cached: false,
            sr,
            scope_phase: 0,
            mod_source_display: [0.0; 14],
        }
    }

    pub fn reset(&mut self, sample_rate: f64) {
        self.reset_reverb(sample_rate, 0.5, 0.9, 0.5);
    }

    pub fn reset_with_params(&mut self, sample_rate: f64, params: &HelmiraParams) {
        self.reset_reverb(
            sample_rate,
            params.reverb_damping.value(),
            params.reverb_feedback.value(),
            params.reverb_size.value(),
        );
        crate::publish_mod_source_display(params, &self.mod_source_display);
        let (poly, mono1, mono2, step) = self.playhead_snapshot();
        crate::publish_playhead(params, poly, mono1, mono2, step);
    }

    fn playhead_snapshot(&self) -> (f32, f32, f32, u32) {
        let mut poly = -1.0_f32;
        let mut newest = 0_u64;
        for voice in &self.voices {
            if voice.assigned && voice.age >= newest {
                newest = voice.age;
                poly = voice.poly_lfo.phase();
            }
        }
        (
            poly,
            self.mono_lfo_1.phase(),
            self.mono_lfo_2.phase(),
            self.step_index,
        )
    }

    fn reset_reverb(&mut self, sample_rate: f64, damping: f32, feedback: f32, size: f32) {
        let sr = sanitize_sr(sample_rate);
        self.sr = sr;
        self.scope_phase = 0;
        self.mod_source_display = [0.0; 14];
        self.mono_lfo_1 = make_poly_lfo(sr);
        self.mono_lfo_2 = make_poly_lfo(sr);
        self.control_smoothing = ControlSmoothing::new(sr);
        self.mono_lfo_1_cache = LfoCache::default();
        self.mono_lfo_2_cache = LfoCache::default();
        self.smooth_random = SmoothRandomClock::new(0x6d2b_79f5);
        self.random_state = 0x1a2b_3c4d;
        self.step_count = 0;
        self.step_offset = 0.0;
        self.step_index = 0;
        self.step_smooth_y = 0.0;
        self.delay_on_cached = false;
        self.reverb_on_cached = false;
        self.delay_l.clear();
        self.delay_r.clear();
        self.delay_damp_l = 0.0;
        self.delay_damp_r = 0.0;
        self.delay_smoother = DelaySmoother::default();
        self.reverb_pre_delay.clear();
        self.reverb_pre_delay_r.clear();
        self.dc_l.reset();
        self.dc_r.reset();
        self.reverb = make_reverb(sr, damping, feedback, size);
        self.mono_floor = MonoFloor::new(sr);
        self.arp = ArpEngine::new();
        self.arp_rng = 0x4a7f_31d2;
        self.arp_was_on = false;
        self.arp_active_note_id = -1;
        self.arp_active_key = 0;
        self.voice_age = 0;
        self.last_note_for_porta = -1.0;
        self.pitch_wheel = 0.0;
        self.mod_wheel = 0.0;
        self.aftertouch = 0.0;
        self.tuning = Tuning::disabled();
        self.sustain_pedal = false;
        for (slot, voice) in self.voices.iter_mut().enumerate() {
            voice.osc1 = make_osc(sr);
            voice.osc2 = make_osc(sr);
            voice.osc1_extra = std::array::from_fn(|_| make_osc(sr));
            voice.osc2_extra = std::array::from_fn(|_| make_osc(sr));
            voice.xmod1 = 0.0;
            voice.xmod2 = 0.0;
            voice.feedback.clear();
            voice.sub = make_osc(sr);
            voice.noise = make_noises(sr, noise_base_seed(slot));
            voice.env = make_env(sr);
            voice.env_shape = EnvShapeTrack::default();
            voice.mod_env = make_env(sr);
            voice.mod_env_shape = EnvShapeTrack::default();
            voice.fil_env = make_env(sr);
            voice.fil_env_shape = EnvShapeTrack::default();
            voice.rebuild_driven_filters(sr);
            voice.formant_cache.invalidate();
            voice.reset_stutter_and_formant();
            (voice.formant_filters, voice.formant_amps) = make_formant_filters(sr);
            voice.poly_lfo = make_poly_lfo(sr);
            voice.poly_lfo_cache = LfoCache::default();
            voice.poly_lfo_amp_mod = 0.0;
            voice.poly_lfo_freq_mod = 0.0;
            voice.poly_lfo_wave_mod = 0.0;
            voice.note_random = 0.0;
            voice.note_id = -1;
            voice.key = 0;
            voice.port_index = 0;
            voice.channel = 0;
            voice.glide_note = 0.0;
            voice.assigned = false;
            voice.gated = false;
            voice.sustained = false;
            voice.velocity = 0.0;
            voice.arp_owned = false;
            voice.arp_source_key = -1;
            voice.host_note_end = true;
            voice.reset_expressions();
        }
        self.pending_ends.clear();
        self.inbound.clear();
        self.mod_routes.clear();
        self.mono_routes = SparseModAccum::default();
        self.last_routes_fp = u64::MAX;
        #[cfg(test)]
        {
            self.rebuild_count = 0;
        }
    }
}

fn sanitize_sr(sample_rate: f64) -> f32 {
    #[allow(clippy::cast_possible_truncation)]
    let sr = sample_rate as f32;
    if sr.is_finite() && sr > 2.1 {
        sr
    } else {
        FALLBACK_SR
    }
}

fn sanitize_bpm(tempo: Option<f64>) -> f32 {
    let Some(tempo) = tempo else {
        return FALLBACK_BPM;
    };
    #[allow(clippy::cast_possible_truncation)]
    let bpm = tempo as f32;
    if bpm.is_finite() && bpm > 0.0 {
        bpm
    } else {
        FALLBACK_BPM
    }
}

impl DspState {
    fn render_range(
        &mut self,
        params: &HelmiraParams,
        buffer: &mut AudioBuffer<'_, f32>,
        from: usize,
        to: usize,
        clock: TempoContext,
    ) {
        let controls = BlockControls::capture(params);
        let outs = buffer.num_outputs();
        let routes_fp = routes_fingerprint(params);
        if routes_fp != self.last_routes_fp {
            rebuild_user_routes(params, &mut self.mod_routes);
            self.last_routes_fp = routes_fp;
            #[cfg(test)]
            {
                self.rebuild_count = self.rebuild_count.wrapping_add(1);
            }
        }
        let routes = &self.mod_routes;

        for channel in 0..outs {
            for sample_index in from..to {
                buffer.output(channel)[sample_index] = 0.0;
            }
        }

        let sr = self.sr;
        let porta_enabled = params.portamento_type.value() >= 0.5;
        let mut voice_configs = [None; MAX_VOICES];
        for (index, voice) in self.voices.iter_mut().enumerate() {
            if !voice.assigned {
                continue;
            }
            let offset = self.tuning.relative_offset(
                i32::from(voice.port_index),
                i32::from(voice.channel),
                i32::from(voice.key),
                u32::try_from(from).unwrap_or(0),
            );
            #[allow(clippy::cast_possible_truncation)]
            {
                let offset = offset as f32;
                voice.host_tuning_st = if offset.is_finite() { offset } else { 0.0 };
            }
            apply_voice_wave(voice, params, sr);
            apply_voice_hz(voice, params);
            apply_amp(params, &mut voice.env);
            apply_mod_env(params, &mut voice.mod_env);
            apply_fil_env(params, &mut voice.fil_env);
            let raw1 = params.osc_1_volume.value();
            let raw2 = params.osc_2_volume.value();
            let raw_sub = params.sub_volume.value();
            let raw_noise = params.noise_volume.value();
            let supersaw1 = supersaw_selected(params.osc_1_waveform.value());
            let supersaw2 = supersaw_selected(params.osc_2_waveform.value());
            let unison_voices1 = if supersaw1 {
                7
            } else {
                unison_voice_count(params.osc_1_unison_voices.value())
            };
            let unison_voices2 = if supersaw2 {
                7
            } else {
                unison_voice_count(params.osc_2_unison_voices.value())
            };
            let detune1 = unison_detune_cents(params.osc_1_unison_detune.value());
            let detune2 = unison_detune_cents(params.osc_2_unison_detune.value());
            let harmonize1 = unison_harmonize(params.unison_1_harmonize.value());
            let harmonize2 = unison_harmonize(params.unison_2_harmonize.value());
            apply_unison_extras(
                &mut voice.osc1_extra,
                sr,
                params.osc_1_waveform.value(),
                unison_voices1,
            );
            apply_unison_extras(
                &mut voice.osc2_extra,
                sr,
                params.osc_2_waveform.value(),
                unison_voices2,
            );
            let base_hz1 = voice.osc1.frequency();
            let base_hz2 = voice.osc2.frequency();
            let config = VoiceRenderConfig {
                raw1,
                raw2,
                raw_sub,
                raw_noise,
                unison_voices1,
                unison_voices2,
                pan1: [(0.0, 0.0); MAX_UNISON],
                pan2: [(0.0, 0.0); MAX_UNISON],
                base_hz1,
                base_hz2,
                base_hz_sub: voice.sub.frequency(),
                base_hz1_extra: std::array::from_fn(|i| {
                    base_hz1
                        * if supersaw1 {
                            supersaw_ratio(i, detune1)
                        } else {
                            unison_ratio(i + 1, unison_voices1, detune1, harmonize1)
                        }
                }),
                base_hz2_extra: std::array::from_fn(|i| {
                    base_hz2
                        * if supersaw2 {
                            supersaw_ratio(i, detune2)
                        } else {
                            unison_ratio(i + 1, unison_voices2, detune2, harmonize2)
                        }
                }),
                unison_scale1: if supersaw1 {
                    1.0
                } else {
                    unison_scale(unison_voices1)
                },
                unison_scale2: if supersaw2 {
                    1.0
                } else {
                    unison_scale(unison_voices2)
                },
                supersaw1,
                supersaw2,
                supersaw_mix1: params.osc_1_supersaw_mix.value().clamp(0.0, 1.0),
                supersaw_mix2: params.osc_2_supersaw_mix.value().clamp(0.0, 1.0),
                cross_mod: params.cross_modulation.value(),
                feedback_amount: params.osc_feedback_amount.value(),
            };
            voice_configs[index] = Some(config);
        }

        let mut display_sources = [0.0_f32; 14];
        // Param base is block-stable; route amount 84 still applies per sample.
        #[allow(clippy::cast_precision_loss)]
        let noise_color_base = params.noise_color.value() as f32;
        for sample_index in from..to {
            let controls = self.control_smoothing.next(controls);
            let mono_lfo_1_amp = self.mono_routes.amount(56);
            let mono_lfo_1_freq = self.mono_routes.amount(57);
            let mono_lfo_1_wave = self.mono_routes.amount(58);
            let mono_lfo_2_amp = self.mono_routes.amount(59);
            let mono_lfo_2_freq = self.mono_routes.amount(60);
            let mono_lfo_2_wave = self.mono_routes.amount(61);
            let mut mono_lfo_1_controls = controls.mono_lfo_1;
            mono_lfo_1_controls.amplitude =
                (mono_lfo_1_controls.amplitude + mono_lfo_1_amp).clamp(-1.0, 1.0);
            mono_lfo_1_controls.settings.free_hz = routed_rate(
                params,
                mono_lfo_1_controls.settings.free_hz,
                mono_lfo_1_freq,
            );
            mono_lfo_1_controls.settings.waveform =
                (mono_lfo_1_controls.settings.waveform + mono_lfo_1_wave).clamp(0.0, 12.0);
            let mut mono_lfo_2_controls = controls.mono_lfo_2;
            mono_lfo_2_controls.amplitude =
                (mono_lfo_2_controls.amplitude + mono_lfo_2_amp).clamp(-1.0, 1.0);
            mono_lfo_2_controls.settings.free_hz = routed_rate(
                params,
                mono_lfo_2_controls.settings.free_hz,
                mono_lfo_2_freq,
            );
            mono_lfo_2_controls.settings.waveform =
                (mono_lfo_2_controls.settings.waveform + mono_lfo_2_wave).clamp(0.0, 12.0);
            let mono_lfo_1 = tick_mono_lfo(
                &mut self.mono_lfo_1,
                &mut self.mono_lfo_1_cache,
                mono_lfo_1_controls,
                clock,
                sr,
                sample_index,
            );
            let mono_lfo_2 = tick_mono_lfo(
                &mut self.mono_lfo_2,
                &mut self.mono_lfo_2_cache,
                mono_lfo_2_controls,
                clock,
                sr,
                sample_index,
            );
            let smooth_random = self.smooth_random.tick(
                smooth_random_hz(
                    params.smooth_random_rate.value() + self.mono_routes.amount(64),
                    params.smooth_random_sync.value(),
                    params.smooth_random_tempo.value(),
                    clock.bpm,
                ),
                sr,
                (controls.smooth_random_smoothing + self.mono_routes.amount(63)).clamp(0.0, 1.0),
            ) * finite_lfo_amp(
                (controls.smooth_random_amplitude + self.mono_routes.amount(62)).clamp(-1.0, 1.0),
            );
            let step_seq = tick_step_seq(
                &mut self.step_count,
                &mut self.step_index,
                &mut self.step_offset,
                &mut self.step_smooth_y,
                params,
                clock,
                sr,
                sample_index,
                self.mono_routes.amount(65),
                self.mono_routes.amount(66),
                self.mono_routes.amount(67),
            );
            let mut mono_src = [0.0_f32; 14];
            mono_src[usize::from(SRC_MONO_LFO_1)] = mono_lfo_1;
            mono_src[usize::from(SRC_MONO_LFO_2)] = mono_lfo_2;
            mono_src[usize::from(SRC_SMOOTH_RANDOM)] = smooth_random;
            mono_src[usize::from(SRC_STEP_SEQ)] = step_seq;
            mono_src[usize::from(SRC_AFTERTOUCH)] = self.aftertouch;
            mono_src[usize::from(SRC_MOD_WHEEL)] = self.mod_wheel;
            mono_src[usize::from(SRC_PITCH_WHEEL)] = self.pitch_wheel;
            let mut mono_route_sources = mono_src;
            let mut mono_route_age = 0;
            for (voice, config) in self.voices.iter_mut().zip(voice_configs.iter().copied()) {
                let Some(mut config) = config else {
                    continue;
                };
                if !voice.assigned {
                    continue;
                }
                let mut lfo_settings = controls.poly_lfo_settings;
                lfo_settings.free_hz =
                    (routed_rate(params, lfo_settings.free_hz, voice.poly_lfo_freq_mod)
                        + finite_mod(voice.pn_poly_lfo_freq_mod))
                    .clamp(0.0078125, 64.0);
                lfo_settings.waveform =
                    (lfo_settings.waveform + voice.poly_lfo_wave_mod).clamp(0.0, 12.0);
                apply_lfo(
                    &mut voice.poly_lfo,
                    &mut voice.poly_lfo_cache,
                    lfo_settings,
                    clock.bpm,
                    sr,
                );
                let poly_lfo = voice.poly_lfo.next_value()
                    * finite_lfo_amp(
                        (controls.poly_lfo_amplitude
                            + voice.poly_lfo_amp_mod
                            + finite_mod(voice.pn_poly_lfo_amp_mod))
                        .clamp(-1.0, 1.0),
                    );
                let mut src = [0.0_f32; 14];
                src[usize::from(SRC_AMP_ENV)] =
                    next_shaped(&mut voice.env, amp_shapes(params), &mut voice.env_shape);
                src[usize::from(SRC_MOD_ENV)] = next_shaped(
                    &mut voice.mod_env,
                    mod_shapes(params),
                    &mut voice.mod_env_shape,
                );
                src[usize::from(SRC_FIL_ENV)] = next_shaped(
                    &mut voice.fil_env,
                    fil_shapes(params),
                    &mut voice.fil_env_shape,
                );
                src[usize::from(SRC_POLY_LFO)] = poly_lfo;
                src[usize::from(SRC_MONO_LFO_1)] = mono_lfo_1;
                src[usize::from(SRC_MONO_LFO_2)] = mono_lfo_2;
                src[usize::from(SRC_RANDOM)] = voice.note_random;
                src[usize::from(SRC_SMOOTH_RANDOM)] = smooth_random;
                src[usize::from(SRC_STEP_SEQ)] = step_seq;
                src[usize::from(SRC_VELOCITY)] = voice.velocity;
                src[usize::from(SRC_AFTERTOUCH)] = self.aftertouch;
                src[usize::from(SRC_NOTE)] = (f32::from(voice.key) / 127.0).clamp(0.0, 1.0);
                src[usize::from(SRC_MOD_WHEEL)] = self.mod_wheel;
                src[usize::from(SRC_PITCH_WHEEL)] = self.pitch_wheel;
                let dst = accumulate_poly_routes(routes, &src);
                if voice.age > mono_route_age {
                    mono_route_sources = src;
                    mono_route_age = voice.age;
                }
                apply_routed_envelopes(params, voice, &dst);
                voice.poly_lfo_amp_mod = dst.amount(44);
                voice.poly_lfo_freq_mod = dst.amount(45);
                voice.poly_lfo_wave_mod = dst.amount(46);
                if dst.routes[..dst.len]
                    .iter()
                    .any(|route| (30..=41).contains(&route.dst) && route.amount != 0.0)
                {
                    let wave1_mod = dst.amount(30);
                    let wave2_mod = dst.amount(31);
                    let sub_wave_mod = dst.amount(32);
                    if wave1_mod != 0.0 {
                        apply_osc_wave(
                            &mut voice.osc1,
                            sr,
                            (params.osc_1_waveform.value() + wave1_mod).clamp(0.0, 12.0),
                        );
                        config.supersaw1 = supersaw_selected(
                            (params.osc_1_waveform.value() + wave1_mod).clamp(0.0, 12.0),
                        );
                    }
                    if wave2_mod != 0.0 {
                        apply_osc_wave(
                            &mut voice.osc2,
                            sr,
                            (params.osc_2_waveform.value() + wave2_mod).clamp(0.0, 12.0),
                        );
                        config.supersaw2 = supersaw_selected(
                            (params.osc_2_waveform.value() + wave2_mod).clamp(0.0, 12.0),
                        );
                    }
                    if sub_wave_mod != 0.0 {
                        apply_osc_wave(
                            &mut voice.sub,
                            sr,
                            (params.sub_waveform.value() + sub_wave_mod).clamp(0.0, 10.0),
                        );
                    }
                    let sub_shuffle = (params.sub_shuffle.value() + dst.amount(33)).clamp(0.0, 1.0);
                    apply_sub_shuffle(&mut voice.sub, sub_shuffle);
                    config.unison_voices1 = if config.supersaw1 {
                        7
                    } else {
                        unison_voice_count(params.osc_1_unison_voices.value() + dst.amount(34))
                    };
                    config.unison_voices2 = if config.supersaw2 {
                        7
                    } else {
                        unison_voice_count(params.osc_2_unison_voices.value() + dst.amount(36))
                    };
                    let detune1 =
                        unison_detune_cents(params.osc_1_unison_detune.value() + dst.amount(35));
                    let detune2 =
                        unison_detune_cents(params.osc_2_unison_detune.value() + dst.amount(37));
                    let base_hz1 = voice.osc1.frequency();
                    let base_hz2 = voice.osc2.frequency();
                    config.base_hz1_extra = std::array::from_fn(|i| {
                        base_hz1
                            * if config.supersaw1 {
                                supersaw_ratio(i, detune1)
                            } else {
                                unison_ratio(
                                    i + 1,
                                    config.unison_voices1,
                                    detune1,
                                    unison_harmonize(params.unison_1_harmonize.value()),
                                )
                            }
                    });
                    config.base_hz2_extra = std::array::from_fn(|i| {
                        base_hz2
                            * if config.supersaw2 {
                                supersaw_ratio(i, detune2)
                            } else {
                                unison_ratio(
                                    i + 1,
                                    config.unison_voices2,
                                    detune2,
                                    unison_harmonize(params.unison_2_harmonize.value()),
                                )
                            }
                    });
                    apply_unison_extras(
                        &mut voice.osc1_extra,
                        sr,
                        (params.osc_1_waveform.value() + wave1_mod).clamp(0.0, 12.0),
                        config.unison_voices1,
                    );
                    apply_unison_extras(
                        &mut voice.osc2_extra,
                        sr,
                        (params.osc_2_waveform.value() + wave2_mod).clamp(0.0, 12.0),
                        config.unison_voices2,
                    );
                    config.unison_scale1 = if config.supersaw1 {
                        1.0
                    } else {
                        unison_scale(config.unison_voices1)
                    };
                    config.unison_scale2 = if config.supersaw2 {
                        1.0
                    } else {
                        unison_scale(config.unison_voices2)
                    };
                    config.supersaw_mix1 =
                        (params.osc_1_supersaw_mix.value() + dst.amount(40)).clamp(0.0, 1.0);
                    config.supersaw_mix2 =
                        (params.osc_2_supersaw_mix.value() + dst.amount(41)).clamp(0.0, 1.0);
                }
                config.pan1 =
                    self.pan_cache[0].get(config.unison_voices1, controls.spread1 + dst.amount(38));
                config.pan2 =
                    self.pan_cache[1].get(config.unison_voices2, controls.spread2 + dst.amount(39));
                let pitch_bend = self.pitch_wheel
                    * (params.pitch_bend_range.value() + dst.amount(53)).clamp(0.0, 48.0);
                let porta_run_seconds = portamento_run_seconds(
                    (params.portamento.value() + dst.amount(54)).clamp(-9.0, -1.0),
                );

                let target_note = f32::from(voice.key);
                voice.glide_note = if porta_enabled {
                    portamento_tick(voice.glide_note, target_note, sr, porta_run_seconds)
                } else {
                    target_note
                };
                let glide_delta = voice.glide_note - target_note;
                // shortcut: fixed 5.5 Hz vibrato LFO until host/expression rate exists.
                const VIBRATO_HZ: f32 = 5.5;
                let vibrato_lfo = if voice.vibrato.abs() > 1e-8 {
                    let phase = voice.vibrato_phase;
                    voice.vibrato_phase = (phase + VIBRATO_HZ / sr).rem_euclid(1.0);
                    (phase * std::f32::consts::TAU).sin() * finite_mod(voice.vibrato)
                } else {
                    0.0
                };
                let pitch = finite_mod(dst.amount(DST_PITCH))
                    + finite_mod(voice.pn_pitch_mod)
                    + finite_mod(voice.host_tuning_st)
                    + finite_mod(voice.ump_pb_st)
                    + vibrato_lfo
                    + pitch_bend
                    + glide_delta;
                let pitch1 = pitch
                    + finite_mod(dst.amount(DST_OSC1_TRANSPOSE))
                    + finite_mod(dst.amount(DST_OSC1_TUNE));
                let pitch2 = pitch
                    + finite_mod(dst.amount(DST_OSC2_TRANSPOSE))
                    + finite_mod(dst.amount(DST_OSC2_TUNE));
                let (hz_mul, hz_mul1, hz_mul2) = pitch_hz_muls(pitch, pitch1, pitch2);
                let valid1 = set_routed_frequency(&mut voice.osc1, config.base_hz1 * hz_mul1, sr);
                let valid2 = set_routed_frequency(&mut voice.osc2, config.base_hz2 * hz_mul2, sr);
                let valid_sub =
                    set_routed_frequency(&mut voice.sub, config.base_hz_sub * hz_mul, sr);
                let mut audible1 = [false; MAX_UNISON - 1];
                for (index, (osc, base_hz)) in voice
                    .osc1_extra
                    .iter_mut()
                    .zip(config.base_hz1_extra)
                    .take(config.unison_voices1.saturating_sub(1))
                    .enumerate()
                {
                    audible1[index] = set_routed_frequency(osc, base_hz * hz_mul1, sr);
                }
                let mut audible2 = [false; MAX_UNISON - 1];
                for (index, (osc, base_hz)) in voice
                    .osc2_extra
                    .iter_mut()
                    .zip(config.base_hz2_extra)
                    .take(config.unison_voices2.saturating_sub(1))
                    .enumerate()
                {
                    audible2[index] = set_routed_frequency(osc, base_hz * hz_mul2, sr);
                }

                let x1 = voice.xmod1;
                let x2 = voice.xmod2;
                let amount =
                    (config.cross_mod + finite_mod(dst.amount(DST_CROSS_MOD))).clamp(0.0, 0.5);
                let mod_active = amount > 0.0;
                let (s1, s2) = if !mod_active {
                    voice.xmod1 = 0.0;
                    voice.xmod2 = 0.0;
                    let s1 = voice.osc1.next_sample();
                    let s2 = voice.osc2.next_sample();
                    (if valid1 { s1 } else { 0.0 }, if valid2 { s2 } else { 0.0 })
                } else {
                    let p1 = voice.osc1.phase();
                    let p2 = voice.osc2.phase();
                    let s1 = if valid1 {
                        cross_sample(&mut voice.osc1, x2)
                    } else {
                        let _ = voice.osc1.next_sample();
                        0.0
                    };
                    let s2 = if valid2 {
                        cross_sample(&mut voice.osc2, x1)
                    } else {
                        let _ = voice.osc2.next_sample();
                        0.0
                    };
                    voice.xmod1 = if valid1 {
                        next_xmod(p1 + x2, amount)
                    } else {
                        0.0
                    };
                    voice.xmod2 = if valid2 {
                        next_xmod(p2 + x1, amount)
                    } else {
                        0.0
                    };
                    (s1, s2)
                };
                let center_index1 = if config.supersaw1 {
                    3
                } else {
                    unison_pan_index(0, config.unison_voices1)
                };
                let center_index2 = if config.supersaw2 {
                    3
                } else {
                    unison_pan_index(0, config.unison_voices2)
                };
                let (gain1_l, gain1_r) = config.pan1[center_index1];
                let (gain2_l, gain2_r) = config.pan2[center_index2];
                let (mut l1, mut r1) = apply_unison_pan(s1, gain1_l, gain1_r);
                let (mut l2, mut r2) = apply_unison_pan(s2, gain2_l, gain2_r);
                let (center_l1, center_r1) = (l1, r1);
                let (center_l2, center_r2) = (l2, r2);
                for (index, (osc, &audible)) in voice
                    .osc1_extra
                    .iter_mut()
                    .zip(&audible1)
                    .take(config.unison_voices1.saturating_sub(1))
                    .enumerate()
                {
                    if !audible {
                        continue;
                    }
                    let sample = if mod_active {
                        cross_sample(osc, x2)
                    } else {
                        osc.next_sample()
                    };
                    if sample.is_finite() {
                        let pan_index = if config.supersaw1 {
                            supersaw_pan_index(index)
                        } else {
                            unison_pan_index(index + 1, config.unison_voices1)
                        };
                        let (gain_l, gain_r) = config.pan1[pan_index];
                        let (pl, pr) = apply_unison_pan(sample, gain_l, gain_r);
                        l1 += pl;
                        r1 += pr;
                    }
                }
                for (index, (osc, &audible)) in voice
                    .osc2_extra
                    .iter_mut()
                    .zip(&audible2)
                    .take(config.unison_voices2.saturating_sub(1))
                    .enumerate()
                {
                    if !audible {
                        continue;
                    }
                    let sample = if mod_active {
                        cross_sample(osc, x1)
                    } else {
                        osc.next_sample()
                    };
                    if sample.is_finite() {
                        let pan_index = if config.supersaw2 {
                            supersaw_pan_index(index)
                        } else {
                            unison_pan_index(index + 1, config.unison_voices2)
                        };
                        let (gain_l, gain_r) = config.pan2[pan_index];
                        let (pl, pr) = apply_unison_pan(sample, gain_l, gain_r);
                        l2 += pl;
                        r2 += pr;
                    }
                }
                if config.supersaw1 {
                    let mix = config.supersaw_mix1;
                    l1 = center_l1 * (1.0 - mix) + (l1 - center_l1) * (mix / 6.0);
                    r1 = center_r1 * (1.0 - mix) + (r1 - center_r1) * (mix / 6.0);
                }
                if config.supersaw2 {
                    let mix = config.supersaw_mix2;
                    l2 = center_l2 * (1.0 - mix) + (l2 - center_l2) * (mix / 6.0);
                    r2 = center_r2 * (1.0 - mix) + (r2 - center_r2) * (mix / 6.0);
                }
                l1 *= config.unison_scale1;
                r1 *= config.unison_scale1;
                l2 *= config.unison_scale2;
                r2 *= config.unison_scale2;
                let gain1 = osc_gain(
                    (config.raw1
                        + finite_mod(voice.pn_osc1_vol_mod)
                        + finite_mod(dst.amount(DST_OSC1_VOLUME)))
                    .clamp(0.0, 1.0),
                );
                let gain2 = osc_gain(
                    (config.raw2
                        + finite_mod(voice.pn_osc2_vol_mod)
                        + finite_mod(dst.amount(DST_OSC2_VOLUME)))
                    .clamp(0.0, 1.0),
                );
                let gain_sub = osc_gain(config.raw_sub + finite_mod(dst.amount(DST_SUB_VOLUME)));
                let gain_noise =
                    osc_gain(config.raw_noise + finite_mod(dst.amount(DST_NOISE_VOLUME)));
                let sub_sample = voice.sub.next_sample();
                let sub = if valid_sub {
                    sub_sample * gain_sub
                } else {
                    0.0
                };
                let noise_color_raw = (noise_color_base + self.mono_routes.amount(84))
                    .round()
                    .clamp(0.0, 2.0);
                #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
                let noise_color = noise_color_raw as i64;
                let noise = next_noise_sample(&mut voice.noise, noise_color_index(noise_color))
                    * gain_noise;
                // Stereo after unison pan. Filter, stutter and formant process L/R.
                let mut left = l1 * gain1 + l2 * gain2 + sub + noise;
                let mut right = r1 * gain1 + r2 * gain2 + sub + noise;
                let feedback_amount = (config.feedback_amount
                    + finite_mod(dst.amount(DST_FEEDBACK)))
                .clamp(-1.0, 1.0);
                let track_tuning = finite_mod(voice.tuning)
                    + finite_mod(voice.host_tuning_st)
                    + finite_mod(voice.ump_pb_st);
                let feedback_period = feedback_period(
                    sr,
                    voice.key,
                    track_tuning + pitch_bend,
                    params.osc_feedback_transpose.value() + dst.amount(42),
                    params.osc_feedback_tune.value() + dst.amount(43),
                );
                let mid_in = 0.5 * (left + right);
                let side = 0.5 * (left - right);
                let mid = voice.feedback.tick(
                    if mid_in.is_finite() { mid_in } else { 0.0 },
                    feedback_period * 2.0_f32.powf(glide_delta / 12.0),
                    feedback_amount,
                );
                let mut filtered = [mid + side, mid - side];
                if controls.filter_on {
                    let keytrack = (controls.keytrack + dst.amount(16)).clamp(-1.0, 1.0);
                    let fil_env_depth = (controls.fil_env_depth
                        + dst.amount(17)
                        + finite_mod(voice.pn_fil_env_depth_mod))
                    .clamp(-128.0, 128.0);
                    let blend =
                        (controls.filter_blend + dst.amount(14) + finite_mod(voice.pn_blend_mod))
                            .clamp(0.0, 2.0);
                    let cutoff = filter_cutoff_hz(
                        controls.cutoff
                            + finite_mod(voice.brightness)
                            + finite_mod(voice.pn_cutoff_mod),
                        keytrack,
                        voice.key,
                        track_tuning,
                        src[usize::from(SRC_FIL_ENV)],
                        fil_env_depth,
                        finite_mod(dst.amount(DST_FIL_CUTOFF)),
                        sr,
                    );
                    let resonance = (controls.resonance + dst.amount(13)).clamp(0.0, 1.0);
                    let q = resonance_to_q(resonance + finite_mod(voice.pn_res_mod));
                    let drive_db = if controls.filter_drive.is_finite() {
                        (controls.filter_drive + dst.amount(15) + finite_mod(voice.pn_drive_mod))
                            .clamp(-60.0, 24.0)
                    } else {
                        0.0
                    };
                    let drive = filter_drive_lin(drive_db);
                    let style = match controls.filter_engine {
                        1 => 3,
                        2 => 4,
                        _ => usize::from(style_index(controls.filter_style)),
                    };
                    let shelf_index = usize::from(shelf_index(controls.filter_shelf));
                    let res_mod = resonance + finite_mod(voice.pn_res_mod);
                    let filter_dirty = voice.filter_cache.update(FilterCoeffInput {
                        cutoff,
                        q,
                        drive_db,
                        style,
                        shelf: shelf_index,
                        tanh_on: controls.filter_tanh,
                        blend,
                    });
                    let moog_q = res_mod.clamp(0.0, 1.0) * 0.95;
                    let driven = DrivenFilterParams {
                        style,
                        drive,
                        tanh_on: controls.filter_tanh,
                        cutoff,
                        q,
                        resonance: res_mod,
                        blend,
                        shelf_index,
                        moog_makeup: 1.0 + 2.0 * (moog_q / 0.95),
                    };
                    if filter_dirty {
                        apply_driven_filter_coeffs(
                            driven,
                            &mut voice.filter,
                            &mut voice.filter2,
                            &mut voice.ladder,
                            &mut voice.steiner,
                            &mut voice.shelves,
                        );
                    }
                    for (channel, sample) in filtered.iter_mut().enumerate() {
                        let input = if sample.is_finite() { *sample } else { 0.0 };
                        *sample = process_driven_filter_sample(
                            input,
                            driven,
                            &mut voice.filter[channel],
                            &mut voice.filter2[channel],
                            &mut voice.ladder[channel],
                            &mut voice.steiner[channel],
                            &mut voice.shelves[channel],
                            &mut voice.filter_adaa[channel],
                        );
                    }
                } else if voice.brightness.abs() > 1e-6 {
                    // Filter off: map brightness onto high shelf so MPE still changes timbre.
                    let brightness_n = (finite_mod(voice.brightness) / 48.0).clamp(0.0, 1.0);
                    // Quantize so slow MPE motion does not recalc shelf coeffs every sample.
                    let brightness_q = (brightness_n * 256.0).round() * (1.0 / 256.0);
                    if voice.brightness_shelf_n != brightness_q {
                        voice.brightness_shelf_n = brightness_q;
                        let fc = 2_000.0_f32.min(sr * 0.45).max(200.0);
                        let gain_db = brightness_q * 12.0;
                        for channel in 0..2 {
                            let _ = voice.shelves[channel][2].set_params(
                                fc,
                                std::f32::consts::FRAC_1_SQRT_2,
                                gain_db,
                            );
                        }
                    }
                    for (channel, sample) in filtered.iter_mut().enumerate() {
                        let input = if sample.is_finite() { *sample } else { 0.0 };
                        *sample = voice.shelves[channel][2].process_sample(input);
                    }
                }
                if controls.stutter_on {
                    filtered = voice.process_stutter(
                        filtered,
                        stutter_hz(
                            params.stutter_frequency.value() + dst.amount(49),
                            params.stutter_sync.value(),
                            params.stutter_tempo.value(),
                            clock.bpm,
                        ),
                        resample_hz(
                            params.stutter_resample_frequency.value() + dst.amount(50),
                            params.stutter_resample_sync.value(),
                            params.stutter_resample_tempo.value(),
                            clock.bpm,
                        ),
                        (controls.stutter_softness + dst.amount(51)).clamp(0.0, 1.0),
                        sr,
                    );
                }
                if controls.formant_on {
                    let formant_x = (controls.formant_x + dst.amount(47)).clamp(0.0, 1.0);
                    let formant_y = (controls.formant_y + dst.amount(48)).clamp(0.0, 1.0);
                    filtered = voice.process_formant(filtered, formant_x, formant_y, sr);
                }
                let amp = src[usize::from(SRC_AMP_ENV)]
                    * voice.volume.clamp(0.0, 4.0)
                    * voice.pressure.clamp(0.0, 1.0)
                    * voice.expression.clamp(0.0, 1.0)
                    * velocity_amp_mul(
                        voice.velocity,
                        (controls.velocity_track + dst.amount(52)).clamp(-1.0, 1.0),
                    )
                    * (1.0 + finite_mod(voice.pn_amp_mod)).max(0.0)
                    * (1.0 + finite_mod(dst.amount(DST_AMP))).max(0.0);
                left = filtered[0] * amp;
                right = filtered[1] * amp;
                let mono = 0.5 * (filtered[0] + filtered[1]) * amp;
                let left_g = if voice.pan <= 0.0 {
                    1.0
                } else {
                    (1.0 - voice.pan).max(0.0)
                };
                let right_g = if voice.pan >= 0.0 {
                    1.0
                } else {
                    (1.0 + voice.pan).max(0.0)
                };
                if outs >= 2 {
                    buffer.output(0)[sample_index] += left * left_g;
                    buffer.output(1)[sample_index] += right * right_g;
                } else {
                    buffer.output(0)[sample_index] += mono;
                }
                if !voice.env.is_active() {
                    #[allow(clippy::cast_possible_truncation)]
                    queue_host_note_end(voice, &mut self.pending_ends, sample_index as u32);
                    voice.assigned = false;
                    voice.gated = false;
                    voice.arp_owned = false;
                    for filter in &mut voice.filter {
                        filter.reset();
                    }
                    for filter in &mut voice.filter2 {
                        filter.reset();
                    }
                    for filter in &mut voice.ladder {
                        filter.reset();
                    }
                    for filter in &mut voice.steiner {
                        filter.reset();
                    }
                    voice.filter_cache.invalidate();
                    voice.filter_adaa = [FilterAdaaState::default(); 2];
                    voice.brightness_shelf_n = f32::NAN;
                    voice.reset_stutter_and_formant();
                    for shelf in voice.shelves.iter_mut().flatten() {
                        shelf.reset();
                    }
                }
            }
            self.mono_routes = accumulate_mono_routes(routes, &mono_route_sources);
            display_sources = mono_route_sources;
        }
        self.mod_source_display = display_sources;
    }

    fn apply_bus_fx(
        &mut self,
        params: &HelmiraParams,
        buffer: &mut AudioBuffer<'_, f32>,
        from: usize,
        to: usize,
        bpm: f32,
    ) {
        let routes = &self.mono_routes;
        apply_distortion(params, routes, buffer, from, to);
        apply_delay(
            params,
            routes,
            buffer,
            from..to,
            self.sr,
            bpm,
            &mut self.delay_l,
            &mut self.delay_r,
            &mut self.delay_damp_l,
            &mut self.delay_damp_r,
            &mut self.delay_smoother,
        );
        apply_dc(buffer, from..to, &mut self.dc_l, &mut self.dc_r);
        apply_reverb(
            params,
            routes,
            buffer,
            from..to,
            self.sr,
            &mut self.reverb,
            &mut self.reverb_pre_delay,
            &mut self.reverb_pre_delay_r,
        );
        let master_gain = params.master.value() * (1.0 + routes.amount(55)).max(0.0);
        // Output bus lock (post voice + FX sum):
        //   Width mid/side → Mono Floor (side HP) → Master → peaks/out
        // Width scales the whole stereo image first so Floor can still fold bass mono
        // under a widened highs/side. Bus is always stereo; guard anyway.
        if buffer.num_outputs() >= 2 {
            let frequency = (params.mono_floor.value() + routes.amount(85)).clamp(0.0, 300.0);
            let mut peak_l = 0.0f32;
            let mut peak_r = 0.0f32;
            for i in from..to {
                let left = buffer.output(0)[i];
                let right = buffer.output(1)[i];
                // 1) Width — AURA-smoothed (`smooth = exp(10)`); `.read()` advances per sample.
                //    0% = mono, 100% = unchanged image, 150% = +50% side (Equilibrium band max).
                let mid = (left + right) * 0.5;
                let side = (left - right) * 0.5 * (params.width.read() * 0.01).clamp(0.0, 1.5);
                let left = mid + side;
                let right = mid - side;
                // 2) Mono Floor — high-pass the side only; mid (incl. bass) stays mono-compatible.
                let (left, right) = self.mono_floor.process(left, right, frequency);
                // 3) Master
                let left = left * master_gain;
                let right = right * master_gain;
                buffer.output(0)[i] = left;
                buffer.output(1)[i] = right;
                let (sample_peak_l, sample_peak_r) =
                    track_output_sample(params, self.scope_phase, left, right, true);
                peak_l = peak_l.max(sample_peak_l);
                peak_r = peak_r.max(sample_peak_r);
                self.scope_phase = self.scope_phase.wrapping_add(1);
            }
            publish_output_peaks(params, peak_l, peak_r);
        } else {
            for channel in 0..buffer.num_outputs() {
                for sample in &mut buffer.output(channel)[from..to] {
                    *sample *= master_gain;
                }
            }
            self.publish_output_metrics(params, buffer, from, to);
        }
    }

    fn publish_output_metrics(
        &mut self,
        params: &HelmiraParams,
        buffer: &mut AudioBuffer<'_, f32>,
        from: usize,
        to: usize,
    ) {
        let mut peak_l = 0.0f32;
        let mut peak_r = 0.0f32;
        let stereo = buffer.num_outputs() >= 2;
        for i in from..to {
            let left = buffer.output(0)[i];
            let right = if stereo { buffer.output(1)[i] } else { left };
            let (sample_peak_l, sample_peak_r) =
                track_output_sample(params, self.scope_phase, left, right, stereo);
            peak_l = peak_l.max(sample_peak_l);
            peak_r = peak_r.max(sample_peak_r);
            self.scope_phase = self.scope_phase.wrapping_add(1);
        }
        publish_output_peaks(params, peak_l, peak_r);
    }
}

fn track_output_sample(
    params: &HelmiraParams,
    scope_phase: usize,
    left: f32,
    right: f32,
    stereo: bool,
) -> (f32, f32) {
    if scope_phase & 15 == 0 {
        let mid = if stereo { (left + right) * 0.5 } else { left };
        params.output_tap.push(&[mid]);
    }
    (left.abs(), right.abs())
}

fn publish_output_peaks(params: &HelmiraParams, peak_l: f32, peak_r: f32) {
    params
        .output_peak_l
        .fetch_max(peak_l.to_bits(), Ordering::Relaxed);
    params
        .output_peak_r
        .fetch_max(peak_r.to_bits(), Ordering::Relaxed);
}

fn arp_hz(params: &HelmiraParams, bpm: f32, frequency_mod: f32) -> f32 {
    if sync_mode(params.arp_sync.value()) == 0 {
        helm_exp_hz((params.arp_frequency.value() + frequency_mod).clamp(-1.0, 4.0))
    } else {
        helm_tempo_hz(bpm, params.arp_tempo.value(), params.arp_sync.value())
    }
}

fn arp_pattern(raw: f32) -> ArpPattern {
    match if raw.is_finite() {
        raw.round().clamp(0.0, 4.0)
    } else {
        0.0
    } {
        0.0 => ArpPattern::Up,
        1.0 => ArpPattern::Down,
        2.0 => ArpPattern::UpDown,
        3.0 => ArpPattern::AsPlayed,
        _ => ArpPattern::Random,
    }
}

fn arp_octaves(raw: f32) -> u8 {
    match if raw.is_finite() {
        raw.round().clamp(1.0, 4.0)
    } else {
        1.0
    } {
        2.0 => 2,
        3.0 => 3,
        4.0 => 4,
        _ => 1,
    }
}

fn release_arp_voices(state: &mut DspState, params: &HelmiraParams) {
    for voice in &mut state.voices {
        if !voice.assigned || !voice.arp_owned {
            continue;
        }
        apply_amp(params, &mut voice.env);
        voice.env.gate_off();
        apply_mod_env(params, &mut voice.mod_env);
        voice.mod_env.gate_off();
        apply_fil_env(params, &mut voice.fil_env);
        voice.fil_env.gate_off();
        voice.gated = false;
    }
    state.arp_active_note_id = -1;
}

fn choke_arp_voices(state: &mut DspState, sample_offset: u32, removed_keys: &[bool; 128]) {
    for voice in &mut state.voices {
        if !voice.assigned
            || voice.host_note_end
            || !usize::try_from(voice.arp_source_key)
                .ok()
                .and_then(|key| removed_keys.get(key))
                .copied()
                .unwrap_or(false)
        {
            continue;
        }
        queue_host_note_end(voice, &mut state.pending_ends, sample_offset);
        voice.env = make_env(state.sr);
        voice.env_shape = EnvShapeTrack::default();
        voice.mod_env = make_env(state.sr);
        voice.mod_env_shape = EnvShapeTrack::default();
        voice.fil_env = make_env(state.sr);
        voice.fil_env_shape = EnvShapeTrack::default();
        for filter in &mut voice.filter {
            filter.reset();
        }
        for filter in &mut voice.filter2 {
            filter.reset();
        }
        for filter in &mut voice.ladder {
            filter.reset();
        }
        for filter in &mut voice.steiner {
            filter.reset();
        }
        voice.filter_cache.invalidate();
        voice.filter_adaa = [FilterAdaaState::default(); 2];
        voice.brightness_shelf_n = f32::NAN;
        voice.reset_stutter_and_formant();
        for shelf in voice.shelves.iter_mut().flatten() {
            shelf.reset();
        }
        voice.poly_lfo = make_poly_lfo(state.sr);
        voice.note_random = 0.0;
        voice.assigned = false;
        voice.gated = false;
        voice.arp_owned = false;
        if state.arp_active_note_id == voice.note_id {
            state.arp_active_note_id = -1;
        }
    }
}

fn apply_arp_event(state: &mut DspState, params: &HelmiraParams, event: ArpEvent) {
    let sample_offset = event.sample_offset;
    if event.on {
        // Use engine-assigned synthetic id; do not mint a second counter here.
        let note_id = event.note_id;
        let note = NoteEvent::on(sample_offset, note_id, event.key, f64::from(event.velocity));
        apply_event(state, params, note);
        for voice in &mut state.voices {
            if voice.assigned && voice.note_id == note_id && voice.key == event.key {
                voice.arp_owned = true;
                voice.arp_source_key = event.source_key;
                voice.host_note_end = false;
                break;
            }
        }
        state.arp_active_note_id = note_id;
        state.arp_active_key = event.key;
    } else {
        // Off carries the same synthetic id/key the engine emitted on the matching On.
        // Sustain holds physical inputs, never the generated step gates.
        for voice in &mut state.voices {
            if voice.assigned
                && voice.arp_owned
                && voice.note_id == event.note_id
                && voice.key == event.key
            {
                release_voice(params, voice);
            }
        }
        if state.arp_active_note_id == event.note_id {
            state.arp_active_note_id = -1;
        }
    }
}

fn render_arp_range(
    state: &mut DspState,
    params: &HelmiraParams,
    buffer: &mut AudioBuffer<'_, f32>,
    mut from: usize,
    to: usize,
    clock: TempoContext,
) {
    if from >= to {
        return;
    }
    let mut out = ArpOutBuf::default();
    while from < to {
        let consumed = state.arp.process_block(
            to - from,
            state.sr,
            arp_hz(params, clock.bpm, state.mono_routes.amount(80)),
            (params.arp_gate.value() + state.mono_routes.amount(81)).clamp(0.0, 1.0),
            arp_octaves(params.arp_octaves.value() + state.mono_routes.amount(82)),
            arp_pattern(params.arp_pattern.value() + state.mono_routes.amount(83)),
            &mut state.arp_rng,
            &mut out,
        );
        let end = from + consumed;
        let mut cursor = from;
        for event in out.events() {
            let relative = usize::try_from(event.sample_offset).unwrap_or(to - from);
            let offset = from + relative.min(to - from);
            if offset > cursor {
                state.render_range(params, buffer, cursor, offset, clock);
            }
            let mut event = *event;
            event.sample_offset = u32::try_from(offset).unwrap_or(u32::MAX);
            apply_arp_event(state, params, event);
            cursor = offset;
        }
        if cursor < end {
            state.render_range(params, buffer, cursor, end, clock);
        }
        from = end;
    }
}

fn arp_address(event: NoteEvent) -> ArpInputAddress {
    ArpInputAddress {
        note_id: event.note_id,
        port_index: event.port_index,
        channel: event.channel,
        key: event.key,
    }
}

fn is_midi_control(event: &aura::MidiEvent) -> bool {
    matches!(
        event.message.status,
        MidiStatus::PitchBend | MidiStatus::ChannelPressure
    ) || (matches!(event.message.status, MidiStatus::ControlChange)
        && matches!(event.message.data1, 1 | 64))
}

fn apply_midi_control(
    state: &mut DspState,
    params: &HelmiraParams,
    message: MidiMessage,
    sample_offset: u32,
) {
    match message.status {
        MidiStatus::PitchBend => {
            if let Some(value) = message.pitch_bend_value() {
                state.pitch_wheel = (f32::from(value) - 8192.0) / 8192.0;
            }
        }
        MidiStatus::ControlChange if message.data1 == 1 => {
            state.mod_wheel = f32::from(message.data2) / 127.0;
        }
        MidiStatus::ControlChange if message.data1 == 64 => {
            if message.data2 >= 64 {
                state.sustain_pedal = true;
                state.arp.set_sustain(true);
            } else {
                clear_sustain(state, params, sample_offset);
            }
        }
        MidiStatus::ChannelPressure => {
            state.aftertouch = f32::from(message.data1) / 127.0;
        }
        _ => {}
    }
}

fn apply_ump_pitch_bends(state: &mut DspState, ump: &UmpBuffer, at: u32) {
    for event in ump.iter_per_note_pitch_bend() {
        if event.sample_offset != at {
            continue;
        }
        let Some(note) = event.packet.note() else {
            continue;
        };
        let Some(raw) = event.packet.per_note_pitch_bend_raw() else {
            continue;
        };
        let st = ump_pb_raw_to_st(raw);
        let channel = event.packet.channel();
        for voice in &mut state.voices {
            if !voice.assigned || voice.key != i16::from(note) {
                continue;
            }
            if voice.channel >= 0
                && channel.is_some_and(|channel| voice.channel != i16::from(channel))
            {
                continue;
            }
            voice.ump_pb_st = st;
        }
    }
}

#[cfg(test)]
mod unison_phase_tests {
    use super::*;

    fn phases(voice: &Voice, second: bool) -> [f32; MAX_UNISON] {
        let (main, extras) = if second {
            (&voice.osc2, &voice.osc2_extra)
        } else {
            (&voice.osc1, &voice.osc1_extra)
        };
        std::array::from_fn(|i| {
            if i == 0 {
                main.phase()
            } else {
                extras[i - 1].phase()
            }
        })
    }

    #[test]
    fn unison_phase_fixed_repeats_and_separates_both_oscillators() {
        let params = HelmiraParams::default();
        params.set_plain(222, 1.0);
        let mut state = DspState::new(48_000.0);
        start_note(&mut state, &params, 0, 1, 60, 1.0);
        let first = phases(&state.voices[0], false);
        assert_ne!(first, [0.0; MAX_UNISON]);
        assert_ne!(first, phases(&state.voices[0], true));
        assert_eq!(first[0], 0.0);
        start_note(&mut state, &params, 0, 2, 60, 1.0);
        assert_eq!(first, phases(&state.voices[0], false));
        params.set_plain(223, 0.5);
        start_note(&mut state, &params, 0, 3, 60, 1.0);
        assert_eq!(
            first,
            phases(&state.voices[0], false),
            "RND midpoint must match the off UI alias"
        );
    }

    #[test]
    fn unison_phase_fixed_patterns_avoid_deep_sine_nulls_at_every_voice_count() {
        let params = HelmiraParams::default();
        let mut state = DspState::new(48_000.0);
        for step in 1..=100 {
            params.set_plain(222, f64::from(step) / 100.0);
            start_note(&mut state, &params, 0, step, 60, 1.0);
            for second in [false, true] {
                let phases = phases(&state.voices[0], second);
                for count in 2..=MAX_UNISON {
                    let (mut real, mut imag) = (0.0_f32, 0.0_f32);
                    for phase in &phases[..count] {
                        let (sin, cos) = (phase * std::f32::consts::TAU).sin_cos();
                        real += cos;
                        imag += sin;
                    }
                    assert!(
                        real.hypot(imag) / count as f32 > 0.35,
                        "deep sine null: amount={step}, voices={count}, osc2={second}"
                    );
                }
            }
        }
    }

    #[test]
    fn unison_phase_random_varies_with_circular_spacing_and_preserves_random_stream() {
        let params = HelmiraParams::default();
        params.set_plain(222, 1.0);
        params.set_plain(223, 1.0);
        let mut state = DspState::new(48_000.0);
        let mut expected_random = state.random_state;
        let mut previous = [0.0; MAX_UNISON];
        for id in 0..128 {
            let expected = next_trigger_random(&mut expected_random);
            start_note(&mut state, &params, 0, id, 60, 1.0);
            assert_eq!(state.voices[0].note_random, expected);
            let current = phases(&state.voices[0], false);
            assert_ne!(current, previous);
            previous = current;
            for second in [false, true] {
                let mut sorted = phases(&state.voices[0], second);
                assert!(
                    sorted
                        .iter()
                        .all(|p| p.is_finite() && (0.0..1.0).contains(p))
                );
                sorted.sort_by(f32::total_cmp);
                for i in 0..MAX_UNISON {
                    let gap = if i + 1 == MAX_UNISON {
                        1.0 - sorted[i] + sorted[0]
                    } else {
                        sorted[i + 1] - sorted[i]
                    };
                    assert!(gap >= 0.25 / MAX_UNISON as f32, "gap {gap}");
                }
            }
        }
    }

    #[test]
    fn unison_phase_amount_scales_offsets_and_zero_preserves_reset() {
        let params = HelmiraParams::default();
        let mut state = DspState::new(48_000.0);
        params.set_plain(222, 1.0);
        start_note(&mut state, &params, 0, 1, 60, 1.0);
        let full = phases(&state.voices[0], false);
        params.set_plain(222, 0.5);
        start_note(&mut state, &params, 0, 2, 60, 1.0);
        assert_eq!(phases(&state.voices[0], false), full.map(|p| p * 0.5));
        params.set_plain(222, 0.0);
        params.set_plain(223, 1.0);
        start_note(&mut state, &params, 0, 3, 60, 1.0);
        assert_eq!(phases(&state.voices[0], false), [0.0; MAX_UNISON]);
        assert_eq!(phases(&state.voices[0], true), [0.0; MAX_UNISON]);
    }

    #[test]
    fn unison_phase_leaves_supersaw_start_phases_unchanged() {
        let params = HelmiraParams::default();
        params.set_plain(9, 11.0);
        let mut original = DspState::new(48_000.0);
        let mut changed = DspState::new(48_000.0);
        start_note(&mut original, &params, 0, 1, 60, 1.0);
        params.set_plain(222, 1.0);
        params.set_plain(223, 1.0);
        start_note(&mut changed, &params, 0, 1, 60, 1.0);
        assert_eq!(
            phases(&original.voices[0], false)[..7],
            phases(&changed.voices[0], false)[..7]
        );
    }

    #[test]
    fn unison_phase_legato_keeps_running_phases() {
        let params = HelmiraParams::default();
        params.set_plain(205, 1.0);
        params.set_plain(222, 1.0);
        params.set_plain(223, 1.0);
        let mut state = DspState::new(48_000.0);
        start_note(&mut state, &params, 0, 1, 60, 1.0);
        state.voices[0].osc1.set_phase(0.37);
        let before = phases(&state.voices[0], false);
        apply_event(&mut state, &params, NoteEvent::on(0, 2, 64, 1.0));
        assert_eq!(state.voices[0].note_id, 2);
        assert_eq!(phases(&state.voices[0], false), before);
    }
}

#[cfg(test)]
mod ump_pitch_bend_tests {
    use super::*;

    #[test]
    fn per_note_pitch_bend_matches_key_and_voice_channel() {
        let params = HelmiraParams::default();
        let mut state = DspState::new(48_000.0);
        start_note(&mut state, &params, 0, 1, 60, 1.0);
        state.voices[0].channel = 1;

        let mut ump = UmpBuffer::new();
        ump.push(0, Ump::midi2_per_note_pitch_bend(0, 0, 60, 0xA000_0000));
        apply_ump_pitch_bends(&mut state, &ump, 0);
        assert_eq!(state.voices[0].ump_pb_st, 0.0);

        let mut ump = UmpBuffer::new();
        ump.push(0, Ump::midi2_per_note_pitch_bend(0, 1, 61, 0xA000_0000));
        apply_ump_pitch_bends(&mut state, &ump, 0);
        assert_eq!(state.voices[0].ump_pb_st, 0.0);

        state.voices[0].channel = -1;
        let mut ump = UmpBuffer::new();
        ump.push(0, Ump::midi2_per_note_pitch_bend(0, 0, 60, 0xA000_0000));
        apply_ump_pitch_bends(&mut state, &ump, 0);
        assert!((state.voices[0].ump_pb_st - 12.0).abs() < 1e-5);
    }
}

fn process_arp_notes(
    state: &mut DspState,
    params: &HelmiraParams,
    buffer: &mut AudioBuffer<'_, f32>,
    events: impl Iterator<Item = NoteEvent>,
    event_buffers: (&MidiBuffer, &UmpBuffer),
    n: usize,
    clock: TempoContext,
) {
    let mut t0 = 0;
    let (midi, ump) = event_buffers;
    let mut events = events.peekable();
    let mut controls = midi.iter().filter(is_midi_control).peekable();
    let mut ump_controls = ump.iter_per_note_pitch_bend().peekable();
    loop {
        let note_offset = events
            .peek()
            .map(|event| (event.sample_offset as usize).min(n));
        let midi_offset = controls
            .peek()
            .map(|event| (event.sample_offset as usize).min(n));
        let ump_offset = ump_controls
            .peek()
            .map(|event| (event.sample_offset as usize).min(n));
        let Some(offset) = note_offset
            .into_iter()
            .chain(midi_offset)
            .chain(ump_offset)
            .min()
        else {
            break;
        };
        let offset = offset.min(n);
        if offset > t0 {
            render_arp_range(state, params, buffer, t0, offset, clock);
            t0 = offset;
        }
        while controls
            .peek()
            .is_some_and(|event| (event.sample_offset as usize).min(n) == offset)
        {
            if let Some(event) = controls.next() {
                apply_midi_control(state, params, event.message, event.sample_offset);
            }
        }
        while events
            .peek()
            .is_some_and(|event| (event.sample_offset as usize).min(n) == offset)
        {
            let Some(event) = events.next() else { continue };
            match event.kind {
                NoteEventKind::On { velocity } => {
                    if !state.tuning.should_play(
                        i32::from(event.port_index),
                        i32::from(event.channel),
                        i32::from(event.key),
                    ) {
                        continue;
                    }
                    let velocity = if velocity.is_finite() {
                        velocity.clamp(0.0, 1.0)
                    } else {
                        0.0
                    };
                    #[allow(clippy::cast_possible_truncation)]
                    state
                        .arp
                        .note_on_addressed(arp_address(event), velocity as f32);
                }
                NoteEventKind::Off { .. } => {
                    state.arp.note_off_addressed(arp_address(event));
                    if state.arp.held_count() == 0 {
                        state.arp.clear();
                        release_arp_voices(state, params);
                    }
                }
                NoteEventKind::Choke => {
                    state.arp.choke(arp_address(event));
                    let removed_keys = flush_arp_input_ends(state, event.sample_offset);
                    choke_arp_voices(state, event.sample_offset, &removed_keys);
                    if state.arp.held_count() == 0 {
                        state.arp.clear();
                    }
                }
                NoteEventKind::Expression { .. }
                | NoteEventKind::ParamMod { .. }
                | NoteEventKind::ParamValue { .. } => {
                    // Host expr/mod may still target live arp voices via wildcard / id match.
                    apply_event(state, params, event);
                }
                NoteEventKind::End => {}
            }
            flush_arp_input_ends(state, event.sample_offset);
        }
        while ump_controls
            .peek()
            .is_some_and(|event| (event.sample_offset as usize).min(n) == offset)
        {
            let _ = ump_controls.next();
        }
        apply_ump_pitch_bends(state, ump, u32::try_from(offset).unwrap_or(u32::MAX));
    }
    render_arp_range(state, params, buffer, t0, n, clock);
}

// Both inputs are sorted. MIDI gates precede native expressions at the same sample.
fn merge_note_events(
    gates: impl Iterator<Item = NoteEvent>,
    expressions: impl Iterator<Item = NoteEvent>,
) -> impl Iterator<Item = NoteEvent> {
    let mut gates = gates.peekable();
    let mut expressions = expressions.peekable();
    std::iter::from_fn(move || match (gates.peek(), expressions.peek()) {
        (Some(gate), Some(expression)) if gate.sample_offset <= expression.sample_offset => {
            gates.next()
        }
        (Some(_), Some(_)) | (None, Some(_)) => expressions.next(),
        (Some(_), None) => gates.next(),
        (None, None) => None,
    })
}

pub fn process(
    state: &mut DspState,
    params: &HelmiraParams,
    buffer: &mut AudioBuffer<'_, f32>,
    context: &mut ProcessContext,
) -> ProcessStatus {
    state.tuning = context.tuning.clone();
    state.delay_on_cached = params.delay_on.value() >= 0.5;
    state.reverb_on_cached = params.reverb_on.value() >= 0.5;
    let n = buffer.num_samples();
    let mut t0 = 0usize;
    let transport = context.transport;
    let clock = TempoContext {
        bpm: sanitize_bpm(transport.and_then(|transport| transport.tempo)),
        position_beats: transport
            .filter(|transport| transport.playing)
            .and_then(|transport| transport.position_beats),
    };
    state.pending_ends.clear();
    state.arp.set_sustain(state.sustain_pedal);
    let latch_on = params.arp_latch.value() > 0.5;
    let latch_was_on = state.arp.latch();
    state.arp.set_latch(latch_on);
    flush_arp_input_ends(state, 0);
    if latch_was_on && !latch_on {
        // Latch 1->0 edge: engine cleared held; release latched arp voices.
        release_arp_voices(state, params);
        state.arp_active_note_id = -1;
    }
    let has_native_notes = context.notes.iter().any(|event| {
        matches!(
            event.kind,
            NoteEventKind::On { .. } | NoteEventKind::Off { .. } | NoteEventKind::Choke
        )
    });
    if params.arp_on.value() >= 0.5 {
        if !state.arp_was_on {
            for voice in &mut state.voices {
                if voice.assigned && (voice.gated || voice.sustained) && !voice.arp_owned {
                    let address = ArpInputAddress {
                        note_id: voice.note_id,
                        port_index: voice.port_index,
                        channel: voice.channel,
                        key: voice.key,
                    };
                    state.arp.note_on_addressed(address, voice.velocity);
                    if voice.sustained {
                        state.arp.note_off_addressed(address);
                    }
                    release_voice(params, voice);
                    voice.arp_source_key = voice.key;
                    voice.host_note_end = false;
                }
            }
        }
        state.arp_was_on = true;
        if !has_native_notes {
            state.inbound.clear();
            append_midi_as_notes(&mut state.inbound, &context.midi);
            let incoming = std::mem::take(&mut state.inbound);
            process_arp_notes(
                state,
                params,
                buffer,
                merge_note_events(incoming.iter(), context.notes.iter()),
                (&context.midi, &context.ump),
                n,
                clock,
            );
            state.inbound = incoming;
        } else {
            process_arp_notes(
                state,
                params,
                buffer,
                context.notes.iter(),
                (&context.midi, &context.ump),
                n,
                clock,
            );
        }
        t0 = n;
    } else {
        if state.arp_was_on {
            release_arp_voices(state, params);
            state.arp.clear();
            flush_arp_input_ends(state, 0);
            state.arp_active_note_id = -1;
        }
        state.arp_was_on = false;
        if !has_native_notes {
            state.inbound.clear();
            append_midi_as_notes(&mut state.inbound, &context.midi);
            let incoming = std::mem::take(&mut state.inbound);
            t0 = apply_notes(
                state,
                params,
                buffer,
                merge_note_events(incoming.iter(), context.notes.iter()),
                (&context.midi, &context.ump),
                t0,
                clock,
            );
            state.inbound = incoming;
        } else {
            t0 = apply_notes(
                state,
                params,
                buffer,
                context.notes.iter(),
                (&context.midi, &context.ump),
                t0,
                clock,
            );
        }
    }
    if t0 < n {
        state.render_range(params, buffer, t0, n, clock);
    }
    // Bus FX once per sample across the whole block. Segment-local bus would
    // double-process when combined with a final full-buffer pass.
    state.apply_bus_fx(params, buffer, 0, n, clock.bpm);
    crate::publish_mod_source_display(params, &state.mod_source_display);
    let (poly, mono1, mono2, step) = state.playhead_snapshot();
    crate::publish_playhead(params, poly, mono1, mono2, step);
    for ev in state.pending_ends.iter() {
        context.notes_out.push(ev);
    }
    if !state.voices.iter().any(|voice| voice.assigned)
        && !(state.arp_was_on && state.arp.held_count() > 0)
        && !state.delay_on_cached
        && !state.reverb_on_cached
    {
        ProcessStatus::Sleep
    } else {
        ProcessStatus::Continue
    }
}

fn apply_notes(
    state: &mut DspState,
    params: &HelmiraParams,
    buffer: &mut AudioBuffer<'_, f32>,
    events: impl Iterator<Item = NoteEvent>,
    event_buffers: (&MidiBuffer, &UmpBuffer),
    mut t0: usize,
    clock: TempoContext,
) -> usize {
    let n = buffer.num_samples();
    let (midi, ump) = event_buffers;
    let mut events = events.peekable();
    let mut controls = midi.iter().filter(is_midi_control).peekable();
    let mut ump_controls = ump.iter_per_note_pitch_bend().peekable();
    loop {
        let note_offset = events
            .peek()
            .map(|event| (event.sample_offset as usize).min(n));
        let midi_offset = controls
            .peek()
            .map(|event| (event.sample_offset as usize).min(n));
        let ump_offset = ump_controls
            .peek()
            .map(|event| (event.sample_offset as usize).min(n));
        let Some(offset) = note_offset
            .into_iter()
            .chain(midi_offset)
            .chain(ump_offset)
            .min()
        else {
            break;
        };
        let offset = offset.min(n);
        if offset > t0 {
            state.render_range(params, buffer, t0, offset, clock);
            t0 = offset;
        }
        while controls
            .peek()
            .is_some_and(|event| (event.sample_offset as usize).min(n) == offset)
        {
            if let Some(event) = controls.next() {
                apply_midi_control(state, params, event.message, event.sample_offset);
            }
        }
        while events
            .peek()
            .is_some_and(|event| (event.sample_offset as usize).min(n) == offset)
        {
            if let Some(event) = events.next() {
                apply_event(state, params, event);
            }
        }
        while ump_controls
            .peek()
            .is_some_and(|event| (event.sample_offset as usize).min(n) == offset)
        {
            let _ = ump_controls.next();
        }
        apply_ump_pitch_bends(state, ump, u32::try_from(offset).unwrap_or(u32::MAX));
    }
    t0
}

#[cfg(test)]
mod performance_voice_tests {
    use super::*;
    use aura::dsp::envelope::EnvelopeState;

    #[test]
    fn helm_rate_and_envelope_modulation_use_raw_domains() {
        assert_eq!(modulated_rate(2.0, 1.0), 4.0);
        assert_eq!(modulated_rate(2.0, -1.0), 1.0);
        assert_eq!(modulated_rate(64.0, 1.0), 64.0);
        assert!((modulated_time(0.01, 0.1) - 0.04).abs() < 1e-6);
        assert_eq!(modulated_time(0.0, -1.0), 0.0);
        assert_eq!(modulated_time(16.0, 1.0), 16.0);
        assert_eq!(helm_lfo_hz(64.0, 0.0, 0.0, 120.0), 64.0);
        assert_eq!(helm_lfo_hz(1.0 / 128.0, 0.0, 0.0, 120.0), 1.0 / 128.0);
    }

    #[test]
    fn legacy_routed_controls_keep_old_seconds_hz_and_route_scales() {
        let params = HelmiraParams::default();
        params.legacy_modulation.store(true, Ordering::Relaxed);
        assert_eq!(routed_time(&params, 0.01, 0.4), 0.01 + 0.4);
        assert_eq!(routed_rate(&params, 2.0, 1.0), 3.0);
        assert_eq!(routed_rate(&params, 20.0, 13.0), 20.0);
        assert_eq!(routed_rate(&params, 0.01, -1.0), 0.01);
        let old_fp = routes_fingerprint(&params);
        params.legacy_modulation.store(false, Ordering::Relaxed);
        assert_ne!(old_fp, routes_fingerprint(&params));
        assert_eq!(routed_rate(&params, 2.0, 1.0), 4.0);
    }

    fn assigned_count(state: &DspState) -> usize {
        state.voices.iter().filter(|voice| voice.assigned).count()
    }

    fn process_test_events(
        state: &mut DspState,
        params: &HelmiraParams,
        notes: NoteBuffer,
        midi: MidiBuffer,
    ) -> ProcessStatus {
        let mut left = [0.0; 8];
        let mut right = [0.0; 8];
        let mut outputs = [&mut left[..], &mut right[..]];
        let mut buffer = AudioBuffer::from_slices_checked(&[], &mut outputs, 8);
        let mut context = ProcessContext::new(48_000.0, 8)
            .with_notes(notes)
            .with_midi(midi);
        process(state, params, &mut buffer, &mut context)
    }

    #[test]
    fn process_sleep_when_silent_with_fx_off() {
        let params = HelmiraParams::default();
        params.set_plain(165, 0.0);
        params.set_plain(171, 0.0);
        let mut state = DspState::new(48_000.0);
        assert!(matches!(
            process_test_events(&mut state, &params, NoteBuffer::new(), MidiBuffer::new()),
            ProcessStatus::Sleep
        ));
    }

    #[test]
    fn process_sleep_wakes_on_note_on() {
        let params = HelmiraParams::default();
        params.set_plain(165, 0.0);
        params.set_plain(171, 0.0);
        let mut state = DspState::new(48_000.0);
        assert!(matches!(
            process_test_events(&mut state, &params, NoteBuffer::new(), MidiBuffer::new()),
            ProcessStatus::Sleep
        ));
        let mut notes = NoteBuffer::new();
        notes.push(NoteEvent::on(0, 1, 60, 1.0));
        assert!(matches!(
            process_test_events(&mut state, &params, notes, MidiBuffer::new()),
            ProcessStatus::Continue
        ));
        assert_eq!(assigned_count(&state), 1);
    }

    #[test]
    fn process_sleep_waits_for_delay_or_reverb_to_be_disabled() {
        for fx_id in [165, 171] {
            let params = HelmiraParams::default();
            params.set_plain(165, 0.0);
            params.set_plain(171, 0.0);
            params.set_plain(fx_id, 1.0);
            let mut state = DspState::new(48_000.0);
            assert!(matches!(
                process_test_events(&mut state, &params, NoteBuffer::new(), MidiBuffer::new()),
                ProcessStatus::Continue
            ));
            assert_eq!(assigned_count(&state), 0);
            params.set_plain(fx_id, 0.0);
            assert!(matches!(
                process_test_events(&mut state, &params, NoteBuffer::new(), MidiBuffer::new()),
                ProcessStatus::Sleep
            ));
        }
    }

    #[test]
    fn polyphony_one_allows_only_one_active_voice() {
        let params = HelmiraParams::default();
        params.set_plain(201, 1.0);
        let mut state = DspState::new(48_000.0);
        apply_event(&mut state, &params, NoteEvent::on(0, 1, 60, 1.0));
        apply_event(&mut state, &params, NoteEvent::on(0, 2, 64, 1.0));
        assert!(assigned_count(&state) <= 1);
    }

    #[test]
    fn polyphony_default_four_caps_fifth_note() {
        let params = HelmiraParams::default();
        let mut state = DspState::new(48_000.0);
        for note_id in 0..5 {
            apply_event(
                &mut state,
                &params,
                NoteEvent::on(0, note_id, 60 + i16::try_from(note_id).unwrap(), 1.0),
            );
        }
        assert!(assigned_count(&state) <= 4);
    }

    #[test]
    fn midi_wheels_and_channel_pressure_update_normalized_state() {
        let params = HelmiraParams::default();
        let mut state = DspState::new(48_000.0);
        let mut left = [0.0; 8];
        let mut right = [0.0; 8];
        let mut outputs = [&mut left[..], &mut right[..]];
        let mut buffer = AudioBuffer::from_slices_checked(&[], &mut outputs, 8);
        let mut context = ProcessContext::new(48_000.0, 8);
        context.midi.push(1, MidiMessage::control_change(0, 1, 127));
        context.midi.push(2, MidiMessage::channel_pressure(0, 64));
        context.midi.push(3, MidiMessage::pitch_bend(0, 16_383));
        process(&mut state, &params, &mut buffer, &mut context);
        assert_eq!(state.mod_wheel, 1.0);
        assert_eq!(state.aftertouch, 64.0 / 127.0);
        assert_eq!(state.pitch_wheel, (16_383.0 - 8192.0) / 8192.0);
    }

    #[test]
    fn portamento_off_is_instant() {
        let params = HelmiraParams::default();
        let mut state = DspState::new(48_000.0);
        start_note(&mut state, &params, 0, 1, 60, 1.0);
        start_note(&mut state, &params, 1, 2, 72, 1.0);
        assert_eq!(state.voices[1].glide_note, 72.0);
        assert_eq!(state.voices[1].osc1.frequency(), midi_note_to_freq(72));
    }

    #[test]
    fn portamento_on_delays_pitch_approach() {
        let params = HelmiraParams::default();
        params.set_plain(203, -1.0);
        params.set_plain(204, 2.0);
        let mut state = DspState::new(48_000.0);
        start_note(&mut state, &params, 0, 1, 60, 1.0);
        start_note(&mut state, &params, 1, 2, 72, 1.0);
        assert_eq!(state.voices[1].glide_note, 60.0);
        let mut left = [0.0; 64];
        let mut right = [0.0; 64];
        let mut outputs = [&mut left[..], &mut right[..]];
        let mut buffer = AudioBuffer::from_slices_checked(&[], &mut outputs, 64);
        state.render_range(
            &params,
            &mut buffer,
            0,
            64,
            TempoContext {
                bpm: FALLBACK_BPM,
                position_beats: None,
            },
        );
        assert!(state.voices[1].glide_note > 60.0 && state.voices[1].glide_note < 66.0);
        let frequency = state.voices[1].osc1.frequency();
        assert!(
            (frequency - midi_note_to_freq(60)).abs() < (frequency - midi_note_to_freq(72)).abs()
        );
    }

    #[test]
    fn portamento_auto_skips_glide_without_another_held_note() {
        let params = HelmiraParams::default();
        params.set_plain(204, 1.0);
        let mut state = DspState::new(48_000.0);
        start_note(&mut state, &params, 0, 1, 60, 1.0);
        state.voices[0].gated = false;
        start_note(&mut state, &params, 1, 2, 72, 1.0);
        assert_eq!(state.voices[1].glide_note, 72.0);
        assert_eq!(state.voices[1].osc1.frequency(), midi_note_to_freq(72));
    }

    #[test]
    fn portamento_auto_glides_when_another_note_is_held() {
        let params = HelmiraParams::default();
        params.set_plain(204, 1.0);
        let mut state = DspState::new(48_000.0);
        start_note(&mut state, &params, 0, 1, 60, 1.0);
        start_note(&mut state, &params, 1, 2, 72, 1.0);
        assert_eq!(state.voices[1].glide_note, 60.0);
    }

    #[test]
    fn legato_second_note_keeps_amp_env_phase() {
        let params = HelmiraParams::default();
        params.set_plain(2, 1.0);
        params.set_plain(205, 1.0);
        let mut state = DspState::new(48_000.0);
        start_note(&mut state, &params, 0, 1, 60, 1.0);
        for _ in 0..128 {
            let _ = state.voices[0].env.next_value();
        }
        let mut expected_env = state.voices[0].env.clone();
        let expected_next = expected_env.next_value();

        apply_event(&mut state, &params, NoteEvent::on(0, 2, 64, 0.8));

        assert_eq!(state.voices[0].note_id, 2);
        assert_eq!(state.voices[0].env.next_value(), expected_next);
        assert!(
            state
                .pending_ends
                .iter()
                .any(|event| matches!(event.kind, NoteEventKind::End) && event.note_id == 1)
        );
    }

    #[test]
    fn legato_retarget_resets_note_local_state_without_retriggering_envelope() {
        let params = HelmiraParams::default();
        params.set_plain(205, 1.0);
        let mut state = DspState::new(48_000.0);
        start_note(&mut state, &params, 0, 1, 60, 1.0);
        let voice = &mut state.voices[0];
        voice.volume = 0.25;
        voice.pan = -0.75;
        voice.tuning = 2.0;
        voice.pressure = 0.2;
        voice.pn_amp_mod = 0.3;
        voice.pn_pitch_mod = 4.0;
        voice.pn_cutoff_mod = 12.0;
        voice.pn_res_mod = 0.4;
        voice.pn_drive_mod = 5.0;
        voice.note_random = 0.123;
        let mut expected_random_state = state.random_state;
        let expected_random = next_trigger_random(&mut expected_random_state);

        let mut expected_env = state.voices[0].env.clone();
        let expected_next = expected_env.next_value();
        apply_event(&mut state, &params, NoteEvent::on(0, 2, 64, 0.8));

        let voice = &state.voices[0];
        let mut actual_env = voice.env.clone();
        assert_eq!(actual_env.next_value(), expected_next);
        assert_eq!(voice.volume, 1.0);
        assert_eq!(voice.pan, 0.0);
        assert_eq!(voice.tuning, 0.0);
        assert_eq!(voice.pressure, 1.0);
        assert_eq!(voice.pn_amp_mod, 0.0);
        assert_eq!(voice.pn_pitch_mod, 0.0);
        assert_eq!(voice.pn_cutoff_mod, 0.0);
        assert_eq!(voice.pn_res_mod, 0.0);
        assert_eq!(voice.pn_drive_mod, 0.0);
        assert_eq!(voice.note_random, expected_random);
    }

    #[test]
    fn sustain_holds_through_note_off() {
        let params = HelmiraParams::default();
        params.set_plain(2, 0.0);
        let mut state = DspState::new(48_000.0);
        let mut pedal_and_on = NoteBuffer::new();
        pedal_and_on.push(NoteEvent::on(0, 1, 60, 1.0));
        let mut pedal_on = MidiBuffer::new();
        pedal_on.push(0, MidiMessage::control_change(0, 64, 127));
        process_test_events(&mut state, &params, pedal_and_on, pedal_on);
        let mut off = NoteBuffer::new();
        off.push(NoteEvent::off(1, 1, 60, 0.0));
        process_test_events(&mut state, &params, off, MidiBuffer::new());
        assert_ne!(state.voices[0].env.state(), EnvelopeState::Release);
    }

    #[test]
    fn arp_on_ungates_held_note_with_long_release() {
        let params = HelmiraParams::default();
        params.set_plain(2, 0.0);
        params.set_plain(3, 0.0);
        params.set_plain(4, 1.0);
        params.set_plain(5, 2.0);
        params.set_plain(6, 1.0);
        params.set_plain(9, 4.0);
        params.set_plain(10, 0.0);
        let mut state = DspState::new(48_000.0);
        let mut on = NoteBuffer::new();
        on.push(NoteEvent::on(0, 1, 60, 1.0));
        process_test_events(&mut state, &params, on, MidiBuffer::new());
        assert!(state.voices[0].gated);
        params.set_plain(178, 1.0);
        process_test_events(&mut state, &params, NoteBuffer::new(), MidiBuffer::new());
        let original = state
            .voices
            .iter()
            .find(|voice| voice.note_id == 1)
            .expect("original voice still tracked");
        assert!(!original.gated);
        assert!(!original.sustained);
        assert!(!original.arp_owned);
        assert_eq!(state.arp.held_count(), 1);
    }

    #[test]
    fn arp_on_ingests_sustained_held_notes() {
        let params = HelmiraParams::default();
        params.set_plain(2, 0.0);
        params.set_plain(4, 1.0);
        let mut state = DspState::new(48_000.0);
        let mut on = NoteBuffer::new();
        on.push(NoteEvent::on(0, 1, 60, 1.0));
        let mut pedal_on = MidiBuffer::new();
        pedal_on.push(0, MidiMessage::control_change(0, 64, 127));
        process_test_events(&mut state, &params, on, pedal_on);
        let mut off = NoteBuffer::new();
        off.push(NoteEvent::off(1, 1, 60, 0.0));
        process_test_events(&mut state, &params, off, MidiBuffer::new());
        assert!(state.voices[0].assigned);
        assert!(state.voices[0].sustained);
        assert!(!state.voices[0].gated);
        params.set_plain(178, 1.0);
        process_test_events(&mut state, &params, NoteBuffer::new(), MidiBuffer::new());
        assert_eq!(state.arp.held_count(), 1);
        assert!(
            !state
                .voices
                .iter()
                .any(|voice| { voice.assigned && voice.sustained && !voice.arp_owned })
        );
    }

    #[test]
    fn sustain_off_releases_held_voices() {
        let params = HelmiraParams::default();
        params.set_plain(2, 0.0);
        let mut state = DspState::new(48_000.0);
        let mut on = NoteBuffer::new();
        on.push(NoteEvent::on(0, 1, 60, 1.0));
        let mut pedal_on = MidiBuffer::new();
        pedal_on.push(0, MidiMessage::control_change(0, 64, 127));
        process_test_events(&mut state, &params, on, pedal_on);
        let mut off = NoteBuffer::new();
        off.push(NoteEvent::off(1, 1, 60, 0.0));
        process_test_events(&mut state, &params, off, MidiBuffer::new());
        assert_ne!(state.voices[0].env.state(), EnvelopeState::Release);
        let mut pedal_off = MidiBuffer::new();
        pedal_off.push(0, MidiMessage::control_change(0, 64, 0));
        process_test_events(&mut state, &params, NoteBuffer::new(), pedal_off);
        assert_eq!(state.voices[0].env.state(), EnvelopeState::Release);
    }

    #[test]
    fn choke_clears_sustain_state() {
        let params = HelmiraParams::default();
        params.set_plain(2, 0.0);
        let mut state = DspState::new(48_000.0);
        let mut on = NoteBuffer::new();
        on.push(NoteEvent::on(0, 1, 60, 1.0));
        on.push(NoteEvent::off(1, 1, 60, 0.0));
        let mut pedal_on = MidiBuffer::new();
        pedal_on.push(0, MidiMessage::control_change(0, 64, 127));
        process_test_events(&mut state, &params, on, pedal_on);
        let mut choke = NoteBuffer::new();
        choke.push(NoteEvent {
            sample_offset: 0,
            note_id: -1,
            port_index: -1,
            channel: -1,
            key: -1,
            kind: NoteEventKind::Choke,
        });
        process_test_events(&mut state, &params, choke, MidiBuffer::new());
        let mut on_off = NoteBuffer::new();
        on_off.push(NoteEvent::on(0, 2, 64, 1.0));
        on_off.push(NoteEvent::off(1, 2, 64, 0.0));
        process_test_events(&mut state, &params, on_off, MidiBuffer::new());
        assert_eq!(state.voices[0].env.state(), EnvelopeState::Release);
    }
}

#[cfg(test)]
mod envelope_tests {
    use super::*;
    use aura::dsp::envelope::EnvelopeState;

    #[test]
    fn mod_route_table_starts_empty_and_reset_clears_routes() {
        let params = HelmiraParams::default();
        params.set_plain(54, f64::from(SRC_MOD_ENV));
        params.set_plain(55, f64::from(DST_FIL_CUTOFF));
        params.set_plain(56, 0.5);
        let mut state = DspState::new(48_000.0);
        assert!(state.mod_routes.is_empty());
        let mut left = [0.0; 1];
        let mut right = [0.0; 1];
        let mut outputs = [&mut left[..], &mut right[..]];
        let mut buffer = AudioBuffer::from_slices_checked(&[], &mut outputs, 1);
        state.render_range(
            &params,
            &mut buffer,
            0,
            1,
            TempoContext {
                bpm: FALLBACK_BPM,
                position_beats: None,
            },
        );
        assert_eq!(state.mod_routes.len(), 1);

        state.reset(48_000.0);

        assert!(state.mod_routes.is_empty());
    }

    #[test]
    fn user_routes_accept_extended_destination_and_scale() {
        let params = HelmiraParams::default();
        params.set_plain(54, 13.0);
        params.set_plain(55, f64::from(D_MAX));
        params.set_plain(56, 1.0);
        let mut routes = ModRouteTable::<64>::new();

        rebuild_user_routes(&params, &mut routes);

        assert_eq!(routes.len(), 1);
        assert_eq!(routes.routes()[0].src, 13);
        assert_eq!(routes.routes()[0].dst, D_MAX);
    }

    #[test]
    fn mod_fil_envelopes_advance_each_rendered_sample() {
        let params = HelmiraParams::default();
        params.set_plain(2, 0.0);
        params.set_plain(3, 0.0);
        params.set_plain(4, 1.0);
        params.set_plain(28, 0.0);
        params.set_plain(29, 4.0);
        params.set_plain(30, 0.5);
        params.set_plain(32, 0.0);
        params.set_plain(33, 4.0);
        params.set_plain(34, 0.5);

        let mut state = DspState::new(48_000.0);
        start_note(&mut state, &params, 0, 1, 69, 1.0);
        let mut left = [0.0; 1];
        let mut right = [0.0; 1];
        let mut outputs = [&mut left[..], &mut right[..]];
        let mut buffer = AudioBuffer::from_slices_checked(&[], &mut outputs, 1);
        state.render_range(
            &params,
            &mut buffer,
            0,
            1,
            TempoContext {
                bpm: FALLBACK_BPM,
                position_beats: None,
            },
        );

        assert_eq!(state.voices[0].mod_env.state(), EnvelopeState::Decay);
        assert_eq!(state.voices[0].fil_env.state(), EnvelopeState::Decay);
    }

    fn mid_attack_peak(shape: f64) -> f32 {
        let params = HelmiraParams::default();
        params.set_plain(1, 1.0);
        params.set_plain(2, 1.0);
        params.set_plain(3, 0.0);
        params.set_plain(4, 1.0);
        params.set_plain(5, 0.0);
        params.set_plain(6, 1.0);
        params.set_plain(10, 0.0);
        params.set_plain(14, 0.0);
        params.set_plain(17, 0.0);
        params.set_plain(142, 0.0);
        params.set_plain(150, 0.0);
        params.set_plain(158, 0.0);
        params.set_plain(161, 0.0);
        params.set_plain(165, 0.0);
        params.set_plain(171, 0.0);
        params.set_plain(208, shape);
        let mut state = DspState::new(48_000.0);
        start_note(&mut state, &params, 0, 1, 69, 1.0);
        let mut left = [0.0; 24_000];
        let mut right = [0.0; 24_000];
        let mut outputs = [&mut left[..], &mut right[..]];
        let mut buffer = AudioBuffer::from_slices_checked(&[], &mut outputs, 24_000);
        state.render_range(
            &params,
            &mut buffer,
            0,
            24_000,
            TempoContext {
                bpm: FALLBACK_BPM,
                position_beats: None,
            },
        );
        left.iter().fold(0.0_f32, |m, &s| m.max(s.abs()))
    }

    #[test]
    fn convex_amp_attack_is_quieter_at_half() {
        let linear = mid_attack_peak(0.0);
        let convex = mid_attack_peak(1.0);
        assert!(linear > 0.01, "linear peak={linear}");
        assert!(convex < linear * 0.5, "convex={convex} linear={linear}");
    }

    #[test]
    fn envelope_shape_params_default_linear() {
        let params = HelmiraParams::default();
        for id in 208..=216 {
            assert_eq!(params.get_plain(id), Some(0.0));
        }
    }
}

#[cfg(test)]
mod poly_lfo_tests {
    use super::*;

    #[test]
    fn poly_lfo_resets_phase_on_note_on() {
        let params = HelmiraParams::default();
        params.set_plain(38, 5.0);
        let mut state = DspState::new(48_000.0);
        start_note(&mut state, &params, 0, 1, 69, 1.0);
        assert_eq!(state.voices[0].poly_lfo.phase(), 0.0);

        let mut left = [0.0; 64];
        let mut right = [0.0; 64];
        let mut outputs = [&mut left[..], &mut right[..]];
        let mut buffer = AudioBuffer::from_slices_checked(&[], &mut outputs, 64);
        state.render_range(
            &params,
            &mut buffer,
            0,
            64,
            TempoContext {
                bpm: FALLBACK_BPM,
                position_beats: None,
            },
        );
        assert!(state.voices[0].poly_lfo.phase() > 0.0);

        start_note(&mut state, &params, 0, 2, 69, 1.0);
        assert_eq!(state.voices[0].poly_lfo.phase(), 0.0);
    }

    fn render_poly_lfo_params(
        amplitude: f64,
        frequency: f64,
        waveform: f64,
        route: bool,
    ) -> Vec<f32> {
        let params = HelmiraParams::default();
        params.set_plain(2, 0.0);
        params.set_plain(3, 0.0);
        params.set_plain(4, 1.0);
        params.set_plain(10, 0.0);
        params.set_plain(37, amplitude);
        params.set_plain(38, frequency);
        params.set_plain(39, waveform);
        if route {
            params.set_plain(54, f64::from(SRC_POLY_LFO));
            params.set_plain(55, f64::from(DST_AMP));
            params.set_plain(56, 1.0);
        }
        let mut state = DspState::new(48_000.0);
        start_note(&mut state, &params, 0, 1, 69, 1.0);
        let mut left = [0.0; 128];
        let mut right = [0.0; 128];
        let mut outputs = [&mut left[..], &mut right[..]];
        let mut buffer = AudioBuffer::from_slices_checked(&[], &mut outputs, 128);
        state.render_range(
            &params,
            &mut buffer,
            0,
            128,
            TempoContext {
                bpm: FALLBACK_BPM,
                position_beats: None,
            },
        );
        left.to_vec()
    }

    #[test]
    fn user_routes_default_match_dry_mix() {
        let baseline = render_poly_lfo_params(1.0, 1.0, 0.0, false);
        let changed = render_poly_lfo_params(0.0, 20.0, 2.0, false);
        assert!(
            baseline
                .iter()
                .zip(changed)
                .all(|(a, b)| a.to_bits() == b.to_bits())
        );
    }

    #[test]
    fn user_route_amp_changes_level() {
        let dry = render_poly_lfo_params(1.0, 1.0, 2.0, false);
        let routed = render_poly_lfo_params(1.0, 1.0, 2.0, true);
        assert!(dry.iter().any(|sample| sample.abs() > 1e-6));
        assert!(routed.iter().zip(dry).any(|(a, b)| (a - b).abs() > 1e-6));
        assert!(routed.iter().all(|sample| sample.is_finite()));
    }

    #[test]
    fn user_route_amount_zero_disables() {
        let params = HelmiraParams::default();
        params.set_plain(2, 0.0);
        params.set_plain(3, 0.0);
        params.set_plain(4, 1.0);
        params.set_plain(10, 0.0);
        params.set_plain(37, 1.0);
        params.set_plain(38, 1.0);
        params.set_plain(39, 2.0);
        params.set_plain(54, f64::from(SRC_POLY_LFO));
        params.set_plain(55, f64::from(DST_AMP));
        params.set_plain(56, 1.0);

        let mut routed = DspState::new(48_000.0);
        start_note(&mut routed, &params, 0, 1, 69, 1.0);
        let mut left = [0.0; 32];
        let mut right = [0.0; 32];
        let mut outputs = [&mut left[..], &mut right[..]];
        let mut buffer = AudioBuffer::from_slices_checked(&[], &mut outputs, 32);
        let clock = TempoContext {
            bpm: FALLBACK_BPM,
            position_beats: None,
        };
        routed.render_range(&params, &mut buffer, 0, 32, clock);
        params.set_plain(56, 0.0);
        routed.render_range(&params, &mut buffer, 0, 32, clock);
        let after_disable = left;

        let dry_params = HelmiraParams::default();
        dry_params.set_plain(2, 0.0);
        dry_params.set_plain(3, 0.0);
        dry_params.set_plain(4, 1.0);
        dry_params.set_plain(10, 0.0);
        dry_params.set_plain(37, 1.0);
        dry_params.set_plain(38, 1.0);
        dry_params.set_plain(39, 2.0);
        let mut dry = DspState::new(48_000.0);
        start_note(&mut dry, &dry_params, 0, 1, 69, 1.0);
        let mut dry_left = [0.0; 32];
        let mut dry_right = [0.0; 32];
        let mut dry_outputs = [&mut dry_left[..], &mut dry_right[..]];
        let mut dry_buffer = AudioBuffer::from_slices_checked(&[], &mut dry_outputs, 32);
        dry.render_range(&dry_params, &mut dry_buffer, 0, 32, clock);
        dry.render_range(&dry_params, &mut dry_buffer, 0, 32, clock);

        assert!(
            after_disable
                .iter()
                .zip(dry_left)
                .all(|(a, b)| (a - b).abs() < 1e-6)
        );
    }

    #[test]
    fn user_route_pitch_scaled_twelve_st() {
        // Square LFO at phase 0 → +1; scale 12 gives +12 semitones.
        let params = HelmiraParams::default();
        params.set_plain(2, 0.0);
        params.set_plain(3, 0.0);
        params.set_plain(4, 1.0);
        params.set_plain(9, 0.0); // sine osc
        params.set_plain(10, 0.0);
        params.set_plain(37, 1.0);
        params.set_plain(38, 1.0);
        params.set_plain(39, 2.0); // square LFO

        let mut dry = DspState::new(48_000.0);
        start_note(&mut dry, &params, 0, 1, 69, 1.0);
        let base_hz = dry.voices[0].osc1.frequency();

        params.set_plain(54, f64::from(SRC_POLY_LFO));
        params.set_plain(55, f64::from(DST_PITCH));
        params.set_plain(56, 1.0);
        let mut routed = DspState::new(48_000.0);
        start_note(&mut routed, &params, 0, 1, 69, 1.0);

        let mut left = [0.0; 1];
        let mut right = [0.0; 1];
        let mut outputs = [&mut left[..], &mut right[..]];
        let mut buffer = AudioBuffer::from_slices_checked(&[], &mut outputs, 1);
        routed.render_range(
            &params,
            &mut buffer,
            0,
            1,
            TempoContext {
                bpm: FALLBACK_BPM,
                position_beats: None,
            },
        );

        let expected = base_hz * 2.0;
        assert!(
            (routed.voices[0].osc1.frequency() - expected).abs() < 1e-3,
            "got {} want ~{expected}",
            routed.voices[0].osc1.frequency()
        );
    }
}

#[cfg(test)]
mod random_source_tests {
    use super::*;

    #[test]
    fn trigger_random_is_stable_within_note_and_changes_on_retrigger() {
        let params = HelmiraParams::default();
        let mut state = DspState::new(48_000.0);
        start_note(&mut state, &params, 0, 1, 69, 1.0);
        let first = state.voices[0].note_random;
        assert!(first.is_finite() && (-1.0..=1.0).contains(&first));
        assert_eq!(state.voices[0].note_random, first);

        start_note(&mut state, &params, 0, 2, 69, 1.0);
        assert_ne!(state.voices[0].note_random, first);
    }

    #[test]
    fn smooth_random_route_changes_level_with_multiple_voices() {
        let params = HelmiraParams::default();
        params.set_plain(2, 0.0);
        params.set_plain(3, 0.0);
        params.set_plain(4, 1.0);
        params.set_plain(10, 0.0);
        params.set_plain(102, 1.0);
        params.set_plain(103, 0.0);
        params.set_plain(193, 20.0);
        params.set_plain(54, 7.0);
        params.set_plain(55, f64::from(DST_AMP));
        params.set_plain(56, 1.0);

        let mut state = DspState::new(48_000.0);
        start_note(&mut state, &params, 0, 1, 60, 1.0);
        start_note(&mut state, &params, 1, 2, 64, 1.0);
        let mut left = [0.0; 4800];
        let mut right = [0.0; 4800];
        let mut outputs = [&mut left[..], &mut right[..]];
        let mut buffer = AudioBuffer::from_slices_checked(&[], &mut outputs, 4800);
        state.render_range(
            &params,
            &mut buffer,
            0,
            4800,
            TempoContext {
                bpm: FALLBACK_BPM,
                position_beats: None,
            },
        );

        assert!(left.iter().all(|sample| sample.is_finite()));
        assert!(left.windows(2).any(|pair| (pair[0] - pair[1]).abs() > 1e-6));
    }
}

#[cfg(test)]
mod smooth_random_clock_tests {
    use super::*;

    #[test]
    fn smooth_random_tempo_hz_matches_helper() {
        assert!((smooth_random_hz(1.0, 0.0, 7.0, 120.0) - 1.0).abs() < 1e-6);
        assert_eq!(smooth_random_hz(1.0, 1.0, 0.0, 120.0), 0.0);
        assert!(
            (smooth_random_hz(1.0, 1.0, 8.0, 120.0) - helm_tempo_hz(120.0, 7.0, 1.0)).abs() < 1e-6
        );
    }

    #[test]
    fn smooth_random_freeze_holds_output() {
        let mut clock = SmoothRandomClock::new(0x6d2b_79f5);
        for _ in 0..48_000 {
            clock.tick(1.0, 48_000.0, 0.0);
        }
        let frozen = clock.tick(0.0, 48_000.0, 0.0);
        for _ in 0..1_000 {
            assert_eq!(clock.tick(0.0, 48_000.0, 0.0), frozen);
        }
    }

    #[test]
    fn smooth_random_free_rate_changes_targets_over_time() {
        let mut clock = SmoothRandomClock::new(0x6d2b_79f5);
        let samples: Vec<f32> = (0..48_000)
            .map(|_| clock.tick(2.0, 48_000.0, 0.0))
            .collect();
        assert!(samples.iter().all(|s| s.is_finite()));
        assert!(samples.windows(2).any(|w| (w[0] - w[1]).abs() > 1e-6));
    }
}

#[cfg(test)]
mod fx_pimp_delay_tests {
    use super::*;

    #[test]
    fn delay_equal_power_mix_half_preserves_more_dry_energy_than_linear() {
        let (dry, wet) = equal_power_mix(0.5);
        assert!((dry * dry + wet * wet - 1.0).abs() < 1e-6);
        assert!((dry - std::f32::consts::FRAC_1_SQRT_2).abs() < 1e-6);
        assert!((wet - std::f32::consts::FRAC_1_SQRT_2).abs() < 1e-6);
    }

    #[test]
    fn delay_feedback_smoothed_no_impulse_spike_on_param_jump() {
        let params = HelmiraParams::default();
        params.set_plain(165, 1.0);
        params.set_plain(166, 0.0);
        params.set_plain(167, 0.5);
        params.set_plain(168, 4.0);
        params.set_plain(169, 0.0);
        let mut delay_l = DelayLine::new(MAX_DELAY_SAMPLES);
        let mut delay_r = DelayLine::new(MAX_DELAY_SAMPLES);
        let mut damp_l = 0.0;
        let mut damp_r = 0.0;
        let mut smoother = DelaySmoother::default();
        let mut left = vec![0.0; 64];
        let mut right = vec![0.0; 64];
        let mut outputs = [&mut left[..], &mut right[..]];
        let mut buffer = AudioBuffer::from_slices_checked(&[], &mut outputs, 64);
        apply_delay(
            &params,
            &SparseModAccum::default(),
            &mut buffer,
            0..64,
            48_000.0,
            120.0,
            &mut delay_l,
            &mut delay_r,
            &mut damp_l,
            &mut damp_r,
            &mut smoother,
        );
        let previous_delay = smoother.delay_l_samples;

        params.set_plain(166, 0.9);
        params.set_plain(168, -2.0);
        let mut left = [1.0];
        let mut right = [0.0];
        let mut outputs = [&mut left[..], &mut right[..]];
        let mut buffer = AudioBuffer::from_slices_checked(&[], &mut outputs, 1);
        apply_delay(
            &params,
            &SparseModAccum::default(),
            &mut buffer,
            0..1,
            48_000.0,
            120.0,
            &mut delay_l,
            &mut delay_r,
            &mut damp_l,
            &mut damp_r,
            &mut smoother,
        );
        let target_delay = (48_000.0 / helm_exp_hz(-2.0)).min(MAX_DELAY_SAMPLES_F);
        assert!(smoother.feedback > 0.0 && smoother.feedback < 0.9);
        assert!(smoother.delay_l_samples > previous_delay);
        assert!(smoother.delay_l_samples < target_delay);
        assert!(left[0].is_finite() && left[0].abs() < 2.0);
    }

    #[test]
    fn delay_damp_flushes_denormal_state() {
        // Direct DSP calls need the same denormal mode as AURA's CLAP callback.
        let _ftz = aura::dsp::fx::FtzDazGuard::new();
        let params = HelmiraParams::default();
        params.set_plain(165, 1.0);
        params.set_plain(197, 0.5);
        let mut delay_l = DelayLine::new(MAX_DELAY_SAMPLES);
        let mut delay_r = DelayLine::new(MAX_DELAY_SAMPLES);
        let mut damp_l = 1.0e-40;
        let mut damp_r = 1.0e-40;
        let mut smoother = DelaySmoother::default();
        let mut left = [0.0];
        let mut right = [0.0];
        let mut outputs = [&mut left[..], &mut right[..]];
        let mut buffer = AudioBuffer::from_slices_checked(&[], &mut outputs, 1);
        apply_delay(
            &params,
            &SparseModAccum::default(),
            &mut buffer,
            0..1,
            48_000.0,
            120.0,
            &mut delay_l,
            &mut delay_r,
            &mut damp_l,
            &mut damp_r,
            &mut smoother,
        );
        assert_eq!(damp_l, 0.0);
        assert_eq!(damp_r, 0.0);
    }

    fn render_delay_stereo(
        spread: f32,
        damp: f32,
        style: f32,
        frames: usize,
        left_only: bool,
    ) -> (Vec<f32>, Vec<f32>) {
        let params = HelmiraParams::default();
        params.set_plain(165, 1.0); // delay on
        params.set_plain(166, 0.5); // feedback
        params.set_plain(167, 1.0); // wet only
        params.set_plain(168, 4.0); // 16 Hz -> 3000 samples @48k
        params.set_plain(217, 4.0);
        params.set_plain(169, 0.0); // free
        params.set_plain(196, f64::from(spread));
        params.set_plain(197, f64::from(damp));
        params.set_plain(198, f64::from(style));
        let mut left = vec![0.0f32; frames];
        let mut right = vec![0.0f32; frames];
        left[0] = 1.0;
        if !left_only {
            right[0] = 1.0;
        }
        let mut outputs = [&mut left[..], &mut right[..]];
        let mut buffer = AudioBuffer::from_slices_checked(&[], &mut outputs, frames);
        let mut dl = DelayLine::new(MAX_DELAY_SAMPLES);
        let mut dr = DelayLine::new(MAX_DELAY_SAMPLES);
        let mut damp_l = 0.0f32;
        let mut damp_r = 0.0f32;
        let mut smoother = DelaySmoother::default();
        apply_delay(
            &params,
            &SparseModAccum::default(),
            &mut buffer,
            0..frames,
            48_000.0,
            120.0,
            &mut dl,
            &mut dr,
            &mut damp_l,
            &mut damp_r,
            &mut smoother,
        );
        (left, right)
    }

    fn argmax_abs(samples: &[f32]) -> usize {
        samples
            .iter()
            .enumerate()
            .max_by(|(_, a), (_, b)| a.abs().partial_cmp(&b.abs()).unwrap())
            .map(|(i, _)| i)
            .unwrap_or(0)
    }

    #[test]
    fn delay_independent_channel_times_and_spread() {
        for (sync, spread, expected_l, expected_r) in [
            (0.0, 0.0, 3000, 6000),
            (0.0, 0.5, 2250, 7500),
            (0.0, -0.5, 3750, 4500),
            (1.0, 0.0, 6000, 12000),
            (2.0, 0.0, 9000, 18000),
            (3.0, 0.0, 4000, 8000),
        ] {
            let params = HelmiraParams::default();
            for (id, value) in [
                (165, 1.0),
                (166, 0.0),
                (167, 1.0),
                (168, 4.0),
                (217, 3.0),
                (169, sync),
                (170, 9.0),
                (218, 8.0),
                (196, spread),
            ] {
                params.set_plain(id, value);
            }
            let frames = 20002;
            let mut left = vec![0.0; frames];
            let mut right = vec![0.0; frames];
            left[0] = 1.0;
            right[0] = 1.0;
            let mut outputs = [&mut left[..], &mut right[..]];
            let mut buffer = AudioBuffer::from_slices_checked(&[], &mut outputs, frames);
            let mut dl = DelayLine::new(MAX_DELAY_SAMPLES);
            let mut dr = DelayLine::new(MAX_DELAY_SAMPLES);
            apply_delay(
                &params,
                &SparseModAccum::default(),
                &mut buffer,
                0..frames,
                48_000.0,
                120.0,
                &mut dl,
                &mut dr,
                &mut 0.0,
                &mut 0.0,
                &mut DelaySmoother::default(),
            );
            // DelayLine reads before writing: first echo follows the delay by one sample.
            assert_eq!(argmax_abs(&left), expected_l + 1);
            assert_eq!(argmax_abs(&right), expected_r + 1);
        }
    }

    fn step_delay_case(
        sync: f64,
        left_steps: f64,
        right_steps: f64,
        unit: f64,
        bpm: f32,
        spread: f64,
        mono: bool,
    ) -> (usize, usize, DelaySmoother) {
        let params = HelmiraParams::default();
        for (id, value) in [
            (165, 1.0),
            (166, 0.0),
            (167, 1.0),
            (168, 4.0),
            (217, 3.0),
            (169, sync),
            (170, unit),
            (218, unit),
            (220, left_steps),
            (221, right_steps),
            (196, spread),
        ] {
            params.set_plain(id, value);
        }
        let frames = 300002;
        let mut left = vec![0.0; frames];
        let mut right = vec![0.0; frames];
        left[0] = 1.0;
        right[0] = 1.0;
        let mut outputs = vec![&mut left[..]];
        if !mono {
            outputs.push(&mut right[..]);
        }
        let mut buffer = AudioBuffer::from_slices_checked(&[], &mut outputs, frames);
        let mut smoother = DelaySmoother::default();
        apply_delay(
            &params,
            &SparseModAccum::default(),
            &mut buffer,
            0..frames,
            48000.0,
            bpm,
            &mut DelayLine::new(MAX_DELAY_SAMPLES),
            &mut DelayLine::new(MAX_DELAY_SAMPLES),
            &mut 0.0,
            &mut 0.0,
            &mut smoother,
        );
        (argmax_abs(&left), argmax_abs(&right), smoother)
    }

    #[test]
    fn delay_steps_support_three_four_and_odd_counts_at_shared_unit() {
        for (l, r, unit, bpm, spread, expected) in [
            (3.0, 4.0, 9.0, 120.0, 0.0, (18001, 24001)),
            (5.0, 7.0, 9.0, 120.0, 0.0, (30001, 42001)),
            (3.0, 4.0, 10.0, 120.0, 0.0, (9001, 12001)),
            (3.0, 4.0, 9.0, 60.0, 0.0, (36001, 48001)),
            (3.0, 4.0, 9.0, 120.0, 0.5, (13501, 30001)),
            (3.4, 3.6, 9.0, 120.0, 0.0, (18001, 24001)),
        ] {
            let (actual_l, actual_r, _) = step_delay_case(1.0, l, r, unit, bpm, spread, false);
            assert_eq!((actual_l, actual_r), expected);
        }
    }

    #[test]
    fn delay_steps_free_mode_ignores_counts_and_mono_uses_left() {
        let (l, r, _) = step_delay_case(0.0, 3.0, 4.0, 9.0, 120.0, 0.0, false);
        assert_eq!((l, r), (3001, 6001));
        let (l, _, _) = step_delay_case(1.0, 3.0, 4.0, 9.0, 120.0, 0.5, true);
        assert_eq!(l, 18001);
    }

    #[test]
    fn delay_steps_multiply_before_clamping_to_buffer_limits() {
        let (_, _, smoother) = step_delay_case(1.0, 3.0, 4.0, 9.0, 1_440_000.0, 0.0, false);
        assert_eq!(smoother.delay_l_samples, 1.5);
        assert_eq!(smoother.delay_r_samples, 2.0);
        let (_, _, smoother) = step_delay_case(1.0, 16.0, 16.0, 7.0, 60.0, 0.0, false);
        assert_eq!(smoother.delay_l_samples, MAX_DELAY_SAMPLES_F);
        assert_eq!(smoother.delay_r_samples, MAX_DELAY_SAMPLES_F);
    }

    #[test]
    fn delay_steps_sanitize_non_finite_and_fractional_counts() {
        for (raw, expected) in [
            (f32::NAN, 1.0),
            (f32::INFINITY, 1.0),
            (-4.0, 1.0),
            (1.49, 1.0),
            (1.5, 2.0),
            (15.6, 16.0),
            (100.0, 16.0),
        ] {
            assert_eq!(delay_step_count(raw), expected);
        }
    }

    #[test]
    fn delay_spread_zero_matches_linked_times() {
        let (l, r) = render_delay_stereo(0.0, 0.0, 0.0, 8000, false);
        let peak_l = argmax_abs(&l[1..]) + 1;
        let peak_r = argmax_abs(&r[1..]) + 1;
        assert!(peak_l > 0);
        assert_eq!(peak_l, peak_r, "spread 0 must keep L/R delay equal");
    }

    #[test]
    fn delay_spread_offsets_left_right() {
        let (l, r) = render_delay_stereo(0.8, 0.0, 0.0, 8000, false);
        let peak_l = argmax_abs(&l[1..]) + 1;
        let peak_r = argmax_abs(&r[1..]) + 1;
        assert!(
            peak_l < peak_r,
            "spread>0 should shorten L vs R: L={peak_l} R={peak_r}"
        );
    }

    #[test]
    fn maximum_tempo_and_spread_delay_keeps_long_right_echo() {
        let params = HelmiraParams::default();
        params.set_plain(165, 1.0);
        params.set_plain(166, 0.0);
        params.set_plain(167, 1.0);
        params.set_plain(169, 1.0);
        params.set_plain(170, 4.0);
        params.set_plain(218, 4.0);
        params.set_plain(196, 1.0);
        let frames = 288_002;
        let mut left = vec![0.0; frames];
        let mut right = vec![0.0; frames];
        left[0] = 1.0;
        right[0] = 1.0;
        let mut outputs = [&mut left[..], &mut right[..]];
        let mut buffer = AudioBuffer::from_slices_checked(&[], &mut outputs, frames);
        let mut delay_l = DelayLine::new(MAX_DELAY_SAMPLES);
        let mut delay_r = DelayLine::new(MAX_DELAY_SAMPLES);
        let mut damp_l = 0.0;
        let mut damp_r = 0.0;
        let mut smoother = DelaySmoother::default();

        apply_delay(
            &params,
            &SparseModAccum::default(),
            &mut buffer,
            0..frames,
            48_000.0,
            120.0,
            &mut delay_l,
            &mut delay_r,
            &mut damp_l,
            &mut damp_r,
            &mut smoother,
        );

        assert!(
            left[96_001] > 0.4,
            "left target={}, peak={}",
            left[96_001],
            argmax_abs(&left)
        );
        assert!((right[288_001] - 1.0).abs() < 1e-6);
    }

    #[test]
    fn delay_damp_reduces_high_frequency_in_echoes() {
        let (bright_l, _) = render_delay_stereo(0.0, 0.0, 0.0, 12000, false);
        let (damp_l, _) = render_delay_stereo(0.0, 1.0, 0.0, 12000, false);
        // Measure HF energy of the repeated echoes only (past the first echo).
        let hf = |s: &[f32]| {
            s[4500..]
                .windows(2)
                .map(|w| (w[1] - w[0]).abs())
                .sum::<f32>()
        };
        assert!(hf(&damp_l) < hf(&bright_l) * 0.5);
        assert!(damp_l.iter().all(|x| x.is_finite()));
    }

    #[test]
    fn delay_ping_pong_crossfeeds_to_right() {
        let (_, r) = render_delay_stereo(0.0, 0.0, 1.0, 12000, true);
        assert!(r.iter().skip(1).any(|x| x.abs() > 1e-6));
    }

    #[test]
    fn delay_style0_dual_mono_no_crossfeed() {
        let (_, r) = render_delay_stereo(0.0, 0.0, 0.0, 4000, true);
        assert!(r.iter().all(|x| x.abs() <= 1e-6));
    }
}

#[cfg(test)]
mod fx_pimp_reverb_tests {
    use super::*;

    fn render_reverb_stereo(pre_delay_ms: f32, size: f32, frames: usize) -> Vec<f32> {
        render_reverb_with_controls(pre_delay_ms, size, 0.9, 1.0, frames)
    }

    fn render_reverb_with_controls(
        pre_delay_ms: f32,
        size: f32,
        time: f32,
        mix: f32,
        frames: usize,
    ) -> Vec<f32> {
        let params = HelmiraParams::default();
        params.set_plain(171, 1.0); // reverb on
        params.set_plain(172, 0.5); // damping
        params.set_plain(173, f64::from(mix));
        params.set_plain(174, f64::from(time));
        params.set_plain(199, f64::from(pre_delay_ms));
        params.set_plain(200, f64::from(size));
        let mut left = vec![0.0f32; frames];
        let mut right = vec![0.0f32; frames];
        left[0] = 1.0; // impulse
        let mut outputs = [&mut left[..], &mut right[..]];
        let mut buffer = AudioBuffer::from_slices_checked(&[], &mut outputs, frames);
        let mut reverb = BusReverb::new(48_000.0);
        let mut pre = DelayLine::new(MAX_PRE_DELAY_SAMPLES);
        let mut pre_r = DelayLine::new(MAX_PRE_DELAY_SAMPLES);
        apply_reverb(
            &params,
            &SparseModAccum::default(),
            &mut buffer,
            0..frames,
            48_000.0,
            &mut reverb,
            &mut pre,
            &mut pre_r,
        );
        left
    }

    fn render_reverb_side_impulse(frames: usize) -> (Vec<f32>, Vec<f32>) {
        let params = HelmiraParams::default();
        params.set_plain(171, 1.0);
        params.set_plain(173, 1.0);
        params.set_plain(174, 0.9);
        let mut left = vec![0.0f32; frames];
        let mut right = vec![0.0f32; frames];
        left[0] = 1.0;
        right[0] = -1.0;
        let mut outputs = [&mut left[..], &mut right[..]];
        let mut buffer = AudioBuffer::from_slices_checked(&[], &mut outputs, frames);
        let mut reverb = BusReverb::new(48_000.0);
        let mut pre = DelayLine::new(MAX_PRE_DELAY_SAMPLES);
        let mut pre_r = DelayLine::new(MAX_PRE_DELAY_SAMPLES);
        apply_reverb(
            &params,
            &SparseModAccum::default(),
            &mut buffer,
            0..frames,
            48_000.0,
            &mut reverb,
            &mut pre,
            &mut pre_r,
        );
        (left, right)
    }

    #[test]
    fn reverb_impulse_tail_energy_after_half_second_above_floor() {
        let impulse = render_reverb_stereo(0.0, 0.5, 48_000);
        let tail_energy = impulse[36_000..]
            .iter()
            .map(|sample| sample * sample)
            .sum::<f32>();
        assert!(impulse.iter().all(|sample| sample.is_finite()));
        assert!(
            tail_energy > 0.0001,
            "tail energy {tail_energy} should beat pre-slice 0.00005896"
        );
    }

    fn render_reverb_width(width: f64, mix: f64, mono: bool) -> (Vec<f32>, Vec<f32>) {
        let params = HelmiraParams::default();
        params.set_plain(171, 1.0);
        params.set_plain(173, mix);
        params.set_plain(219, width);
        let frames = 8000;
        let mut left = vec![0.0; frames];
        let mut right = vec![0.0; frames];
        left[0] = 1.0;
        right[0] = -0.3;
        let mut outputs = vec![&mut left[..]];
        if !mono {
            outputs.push(&mut right[..]);
        }
        let mut buffer = AudioBuffer::from_slices_checked(&[], &mut outputs, frames);
        apply_reverb(
            &params,
            &SparseModAccum::default(),
            &mut buffer,
            0..frames,
            48_000.0,
            &mut BusReverb::new(48_000.0),
            &mut DelayLine::new(MAX_PRE_DELAY_SAMPLES),
            &mut DelayLine::new(MAX_PRE_DELAY_SAMPLES),
        );
        (left, right)
    }

    #[test]
    fn reverb_width_scales_only_wet_side_and_preserves_mono() {
        let (narrow_l, narrow_r) = render_reverb_width(0.0, 1.0, false);
        let (normal_l, normal_r) = render_reverb_width(100.0, 1.0, false);
        let (wide_l, wide_r) = render_reverb_width(150.0, 1.0, false);
        assert!(
            normal_l
                .iter()
                .zip(&normal_r)
                .any(|(l, r)| (l - r).abs() > 1e-4)
        );
        for i in 0..normal_l.len() {
            assert!((narrow_l[i] - narrow_r[i]).abs() < 1e-7);
            assert!((wide_l[i] + wide_r[i] - normal_l[i] - normal_r[i]).abs() < 1e-6);
            assert!((wide_l[i] - wide_r[i] - 1.5 * (normal_l[i] - normal_r[i])).abs() < 1e-6);
        }
        assert_eq!(
            render_reverb_width(0.0, 0.0, false),
            render_reverb_width(150.0, 0.0, false)
        );
        let (mono_narrow, _) = render_reverb_width(0.0, 1.0, true);
        let (mono_wide, _) = render_reverb_width(150.0, 1.0, true);
        for (a, b) in mono_narrow.iter().zip(mono_wide) {
            assert!((a - b).abs() < 1e-7);
        }
    }

    #[test]
    fn reverb_equal_power_mix_at_half() {
        let dry = render_reverb_with_controls(0.0, 0.5, 0.9, 0.0, 1)[0];
        let half = render_reverb_with_controls(0.0, 0.5, 0.9, 0.5, 1)[0];
        assert!((half / dry - std::f32::consts::FRAC_1_SQRT_2).abs() < 1e-5);
    }

    #[test]
    fn reverb_preserves_stereo_side_input_in_wet_signal() {
        let (left, right) = render_reverb_side_impulse(8_000);
        let energy = left.iter().chain(&right).map(|x| x * x).sum::<f32>();
        assert!(
            energy > 1e-6,
            "stereo side impulse lost in reverb: {energy}"
        );
    }

    #[test]
    fn reverb_time_endpoints_are_finite_and_tail_energy_is_monotone() {
        let tail_energy = |time| {
            let impulse = render_reverb_with_controls(0.0, 0.5, time, 1.0, 48_000);
            assert!(impulse.iter().all(|sample| sample.is_finite()));
            impulse[36_000..]
                .iter()
                .map(|sample| sample * sample)
                .sum::<f32>()
        };
        let short = tail_energy(0.0);
        let middle = tail_energy(0.5);
        let long = tail_energy(1.0);
        assert!(
            short < middle && middle < long,
            "tail energy {short}, {middle}, {long}"
        );
    }

    fn onset(samples: &[f32]) -> usize {
        samples
            .iter()
            .position(|x| x.abs() > 1e-6)
            .unwrap_or(samples.len())
    }

    #[test]
    fn reverb_pre_delay_shifts_wet_onset() {
        let no_pre = render_reverb_stereo(0.0, 0.5, 12000);
        let pre_50 = render_reverb_stereo(50.0, 0.5, 12000);
        let a = onset(&no_pre);
        let b = onset(&pre_50);
        assert!(
            b > a + 2000,
            "pre-delay 50ms should shift wet onset ~2400 samples: {a} vs {b}"
        );
    }

    #[test]
    fn reverb_size_changes_tail_and_stays_finite() {
        let small = render_reverb_stereo(0.0, 0.0, 8000);
        let large = render_reverb_stereo(0.0, 1.0, 8000);
        let energy = |s: &[f32]| s.iter().map(|x| x * x).sum::<f32>();
        assert!(small.iter().all(|x| x.is_finite()));
        assert!(large.iter().all(|x| x.is_finite()));
        assert!(
            (energy(&small) - energy(&large)).abs() > 1e-6,
            "size must change impulse tail: {} vs {}",
            energy(&small),
            energy(&large)
        );
    }
}

#[cfg(test)]
mod destination_tests {
    use super::*;

    fn route_params(dst: u16) -> HelmiraParams {
        let params = HelmiraParams::default();
        params.set_plain(1, 1.0);
        params.set_plain(2, 0.0);
        params.set_plain(3, 0.0);
        params.set_plain(4, 1.0);
        params.set_plain(10, 0.0);
        params.set_plain(13, 0.0);
        params.set_plain(54, f64::from(SRC_AMP_ENV));
        params.set_plain(55, f64::from(dst));
        params.set_plain(56, 1.0);
        params
    }

    fn render(params: &HelmiraParams, samples: usize) -> (Vec<f32>, DspState) {
        let mut state = DspState::new(48_000.0);
        start_note(&mut state, params, 0, 1, 69, 1.0);
        let mut left = vec![0.0; samples];
        let mut right = vec![0.0; samples];
        let mut outputs = [&mut left[..], &mut right[..]];
        let mut buffer = AudioBuffer::from_slices_checked(&[], &mut outputs, samples);
        state.render_range(
            params,
            &mut buffer,
            0,
            samples,
            TempoContext {
                bpm: FALLBACK_BPM,
                position_beats: None,
            },
        );
        (left, state)
    }

    #[test]
    fn dest_osc1_vol_route_changes_level() {
        let dry_params = route_params(3);
        dry_params.set_plain(56, 0.0);
        let routed_params = route_params(3);
        let dry = render(&dry_params, 64).0;
        let wet = render(&routed_params, 64).0;
        assert!(wet.iter().zip(dry).any(|(a, b)| (a - b).abs() > 1e-6));
    }

    #[test]
    fn dest_cross_mod_route_changes_when_osc2_muted() {
        let dry_params = route_params(7);
        dry_params.set_plain(56, 0.0);
        let routed_params = route_params(7);
        let dry = render(&dry_params, 64).0;
        let wet = render(&routed_params, 64).0;
        assert!(wet.iter().zip(dry).any(|(a, b)| (a - b).abs() > 1e-6));
    }

    #[test]
    fn resonance_route_changes_filter_response() {
        let dry_params = route_params(13);
        dry_params.set_plain(142, 1.0);
        dry_params.set_plain(56, 0.0);
        let routed_params = route_params(13);
        routed_params.set_plain(142, 1.0);
        let dry = render(&dry_params, 128).0;
        let wet = render(&routed_params, 128).0;
        assert!(wet.iter().zip(dry).any(|(a, b)| (a - b).abs() > 1.0e-6));
    }

    #[test]
    fn formant_y_route_changes_formant_path() {
        let dry_params = route_params(48);
        dry_params.set_plain(158, 1.0);
        dry_params.set_plain(56, 0.0);
        let routed_params = route_params(48);
        routed_params.set_plain(158, 1.0);
        let dry = render(&dry_params, 128).0;
        let wet = render(&routed_params, 128).0;
        assert!(wet.iter().zip(dry).any(|(a, b)| (a - b).abs() > 1.0e-6));
    }

    #[test]
    fn fil_env_depth_route_changes_cutoff_motion() {
        let dry_params = route_params(17);
        dry_params.set_plain(142, 1.0);
        dry_params.set_plain(32, 0.0);
        dry_params.set_plain(33, 4.0);
        dry_params.set_plain(34, 0.0);
        dry_params.set_plain(56, 0.0);
        let routed_params = route_params(17);
        routed_params.set_plain(142, 1.0);
        routed_params.set_plain(32, 0.0);
        routed_params.set_plain(33, 4.0);
        routed_params.set_plain(34, 0.0);
        let dry = render(&dry_params, 128).0;
        let wet = render(&routed_params, 128).0;
        assert!(wet.iter().zip(dry).any(|(a, b)| (a - b).abs() > 1.0e-6));
    }

    #[test]
    fn dest_osc1_transpose_traverses_full_range() {
        let params = route_params(9);
        params.set_plain(7, -48.0);
        let (_, state) = render(&params, 1);
        let base = aura::midi::midi_note_to_freq(69);
        // Full depth traverses -48 to +48 semitones, ending four octaves above the key.
        assert!((state.voices[0].osc1.frequency() - base * 16.0).abs() < 1e-2);
    }

    #[test]
    fn routed_frequency_rejects_nyquist_crossings_and_restores() {
        let mut osc = make_osc(48_000.0);
        assert!(set_routed_frequency(&mut osc, 440.0, 48_000.0));
        assert!(!set_routed_frequency(&mut osc, 28_160.0, 48_000.0));
        assert_eq!(osc.frequency(), 440.0);
        assert!(set_routed_frequency(&mut osc, 220.0, 48_000.0));
        assert_eq!(osc.frequency(), 220.0);

        assert!(!set_routed_frequency(&mut osc, 25_000.0, 48_000.0));
        assert!(set_routed_frequency(&mut osc, 1_760.0, 48_000.0));
        assert_eq!(osc.frequency(), 1_760.0);
    }
}

#[cfg(test)]
mod step_seq_tests {
    use super::*;

    fn params() -> HelmiraParams {
        let params = HelmiraParams::default();
        params.set_plain(1, 1.0);
        params.set_plain(2, 0.0);
        params.set_plain(3, 0.0);
        params.set_plain(4, 1.0);
        params.set_plain(10, 0.0);
        params.set_plain(106, 0.0);
        params.set_plain(108, 0.0);
        params
    }

    fn render(
        params: &HelmiraParams,
        state: &mut DspState,
        samples: usize,
        clock: TempoContext,
    ) -> Vec<f32> {
        let mut left = vec![0.0; samples];
        let mut right = vec![0.0; samples];
        let mut outputs = [&mut left[..], &mut right[..]];
        let mut buffer = AudioBuffer::from_slices_checked(&[], &mut outputs, samples);
        state.render_range(params, &mut buffer, 0, samples, clock);
        left
    }

    fn free_clock() -> TempoContext {
        TempoContext {
            bpm: FALLBACK_BPM,
            position_beats: None,
        }
    }

    #[test]
    fn step_seq_empty_routes_stay_dry() {
        let baseline = params();
        let changed = params();
        changed.set_plain(104, 32.0);
        changed.set_plain(105, 20.0);
        changed.set_plain(109, 0.5);
        changed.set_plain(110, 1.0);
        changed.set_plain(111, -1.0);
        let mut a = DspState::new(48_000.0);
        let mut b = DspState::new(48_000.0);
        start_note(&mut a, &baseline, 0, 1, 69, 1.0);
        start_note(&mut b, &changed, 0, 1, 69, 1.0);
        let a = render(&baseline, &mut a, 128, free_clock());
        let b = render(&changed, &mut b, 128, free_clock());
        assert!(a.iter().zip(b).all(|(x, y)| x.to_bits() == y.to_bits()));
    }

    #[test]
    fn step_seq_route_amp_changes_level() {
        let dry_params = params();
        let routed_params = params();
        routed_params.set_plain(110, 1.0);
        routed_params.set_plain(105, 10.0);
        routed_params.set_plain(109, 0.0);
        routed_params.set_plain(54, 8.0);
        routed_params.set_plain(55, f64::from(DST_AMP));
        routed_params.set_plain(56, 1.0);
        let mut dry = DspState::new(48_000.0);
        let mut routed = DspState::new(48_000.0);
        start_note(&mut dry, &dry_params, 0, 1, 69, 1.0);
        start_note(&mut routed, &routed_params, 0, 1, 69, 1.0);
        let dry = render(&dry_params, &mut dry, 64, free_clock());
        let wet = render(&routed_params, &mut routed, 64, free_clock());
        assert!(dry.iter().any(|sample| sample.abs() > 1e-6));
        assert!(wet.iter().zip(dry).any(|(a, b)| (a - b).abs() > 1e-6));
        assert!(wet.iter().all(|sample| sample.is_finite()));
    }

    #[test]
    fn step_seq_advances_once_two_voices() {
        let params = params();
        params.set_plain(104, 4.0);
        params.set_plain(105, 10.0);
        let mut state = DspState::new(48_000.0);
        start_note(&mut state, &params, 0, 1, 60, 1.0);
        start_note(&mut state, &params, 1, 2, 64, 1.0);
        let _ = render(&params, &mut state, 4_801, free_clock());
        assert_eq!(state.step_index, 1, "offset {}", state.step_offset);
        assert!(state.step_offset < 0.001 || state.step_offset > 0.999);
    }

    #[test]
    fn step_seq_one_step_stays_on_step_zero() {
        let params = params();
        params.set_plain(104, 1.0);
        params.set_plain(105, 20.0);
        let mut state = DspState::new(48_000.0);
        start_note(&mut state, &params, 0, 1, 60, 1.0);
        let _ = render(&params, &mut state, 24_000, free_clock());
        assert_eq!(state.step_index, 0);
    }

    #[test]
    fn step_seq_retrigger_resets_on_note_on() {
        let params = params();
        params.set_plain(105, 10.0);
        params.set_plain(110, -0.5);
        let mut state = DspState::new(48_000.0);
        start_note(&mut state, &params, 0, 1, 60, 1.0);
        let _ = render(&params, &mut state, 4_801, free_clock());
        assert_eq!(state.step_index, 1);

        params.set_plain(108, 1.0);
        start_note(&mut state, &params, 0, 2, 64, 1.0);
        assert_eq!(state.step_index, 0);
        assert_eq!(state.step_offset, 0.0);
        assert_eq!(state.step_smooth_y, -0.5);
    }

    #[test]
    fn step_seq_playhead_without_beats_advances_freely() {
        let params = params();
        params.set_plain(108, 2.0);
        params.set_plain(105, 10.0);
        let mut state = DspState::new(48_000.0);
        start_note(&mut state, &params, 0, 1, 60, 1.0);
        let _ = render(&params, &mut state, 4_801, free_clock());
        assert_eq!(state.step_index, 1);
    }

    #[test]
    fn step_seq_synced_playhead_tracks_beats() {
        let params = params();
        params.set_plain(108, 2.0);
        params.set_plain(106, 1.0);
        params.set_plain(107, 7.0);
        let mut state = DspState::new(48_000.0);
        start_note(&mut state, &params, 0, 1, 60, 1.0);
        let _ = render(
            &params,
            &mut state,
            1,
            TempoContext {
                bpm: 120.0,
                position_beats: Some(2.25),
            },
        );
        assert_eq!(state.step_index, 2);
        assert!((state.step_offset - 0.25).abs() < 1e-6);
    }

    #[test]
    fn step_seq_smoothing_uses_half_life() {
        let params = params();
        params.set_plain(105, 0.01);
        params.set_plain(109, 0.1);
        params.set_plain(110, 1.0);
        let mut state = DspState::new(48_000.0);
        start_note(&mut state, &params, 0, 1, 60, 1.0);
        let _ = render(&params, &mut state, 4_800, free_clock());
        assert!((state.step_smooth_y - 0.5).abs() < 1e-3);
    }

    #[test]
    fn step_phase_wrap_is_bounded_for_low_sample_rates() {
        let mut count = 0_i64;
        let mut offset = 0.25_f64;
        // rate/sr = 0.5 / 0.0078125 = 64 wraps this sample — still finite + bounded.
        advance_step_phase(&mut count, &mut offset, 0.5, 0.0078125);
        assert_eq!(count, 64);
        assert!((offset - 0.25).abs() < 1e-6);
    }

    #[test]
    fn slow_step_phase_advances_at_high_sample_rate() {
        let mut count = 0_i64;
        let mut offset = 0.5_f64;
        advance_step_phase(&mut count, &mut offset, 0.01, 384_000.0);
        assert_eq!(count, 0);
        assert!(offset > 0.5);
    }

    #[test]
    fn step_seq_tempo_rate_matches_lfo_helper() {
        let params = params();
        params.set_plain(106, 1.0);
        params.set_plain(107, 7.0);
        let mut state = DspState::new(48_000.0);
        start_note(&mut state, &params, 0, 1, 60, 1.0);
        let _ = render(&params, &mut state, 24_100, free_clock());
        assert_eq!(state.step_index, 1, "offset {}", state.step_offset);
        assert!((helm_lfo_hz(4.0, 1.0, 7.0, FALLBACK_BPM) - 2.0).abs() < 1e-6);
    }

    #[test]
    fn index_from_step_count_forward_wraps() {
        assert_eq!(index_from_step_count(0, 0, 4), 0);
        assert_eq!(index_from_step_count(3, 0, 4), 3);
        assert_eq!(index_from_step_count(4, 0, 4), 0);
        assert_eq!(index_from_step_count(-1, 0, 4), 3);
    }

    #[test]
    fn index_from_step_count_backward_mirrors() {
        assert_eq!(index_from_step_count(0, 1, 4), 3);
        assert_eq!(index_from_step_count(1, 1, 4), 2);
        assert_eq!(index_from_step_count(3, 1, 4), 0);
        assert_eq!(index_from_step_count(4, 1, 4), 3);
    }

    #[test]
    fn index_from_step_count_pendulum_bounce_ends_once() {
        // N=4 → 0,1,2,3,2,1 | 0,1,...
        let got: Vec<_> = (0..8).map(|n| index_from_step_count(n, 2, 4)).collect();
        assert_eq!(got, vec![0, 1, 2, 3, 2, 1, 0, 1]);
        assert_eq!(index_from_step_count(0, 2, 1), 0);
    }

    #[test]
    fn step_seq_backward_free_run_starts_at_last_step() {
        let params = params();
        params.set_plain(104, 4.0);
        params.set_plain(105, 10.0);
        params.set_plain(191, 1.0); // Backward
        params.set_plain(110, 0.1);
        params.set_plain(111, 0.2);
        params.set_plain(112, 0.3);
        params.set_plain(113, 0.4);
        let mut state = DspState::new(48_000.0);
        start_note(&mut state, &params, 0, 1, 60, 1.0);
        // One sample: count still 0 → last step (index 3).
        let _ = render(&params, &mut state, 1, free_clock());
        assert_eq!(state.step_index, 3);
        assert!((state.step_smooth_y - 0.4).abs() < 1e-5);
        // After 1 step advance (~4800 samples @ 10 Hz): count 1 → index 2.
        let _ = render(&params, &mut state, 4_800, free_clock());
        assert_eq!(state.step_index, 2);
    }

    #[test]
    fn step_seq_playhead_backward_maps_rule2() {
        let params = params();
        params.set_plain(104, 4.0);
        params.set_plain(108, 2.0);
        params.set_plain(106, 1.0);
        params.set_plain(107, 7.0);
        params.set_plain(191, 1.0); // Backward
        let mut state = DspState::new(48_000.0);
        start_note(&mut state, &params, 0, 1, 60, 1.0);
        // total_steps = 2.25 → forward would be 2; backward → (4-1)-(2) = 1
        let _ = render(
            &params,
            &mut state,
            1,
            TempoContext {
                bpm: 120.0,
                position_beats: Some(2.25),
            },
        );
        assert_eq!(state.step_index, 1);
        assert!((state.step_offset - 0.25).abs() < 1e-6);
    }

    #[test]
    fn step_seq_pendulum_playhead_bounce() {
        let params = params();
        params.set_plain(104, 4.0);
        params.set_plain(108, 2.0);
        params.set_plain(106, 1.0);
        params.set_plain(107, 7.0);
        params.set_plain(191, 2.0); // Pendulum
        let mut state = DspState::new(48_000.0);
        start_note(&mut state, &params, 0, 1, 60, 1.0);
        // total_steps floor 5 → pendulum index 1 (0,1,2,3,2,1)
        let _ = render(
            &params,
            &mut state,
            1,
            TempoContext {
                bpm: 120.0,
                position_beats: Some(5.0),
            },
        );
        assert_eq!(state.step_index, 1);
    }
}

#[cfg(test)]
mod mono_lfo_tempo_tests {
    use super::*;

    #[test]
    fn synced_ratio_table_matches_helm() {
        let beats = [
            128.0, 64.0, 32.0, 16.0, 8.0, 4.0, 2.0, 1.0, 0.5, 0.25, 0.125, 0.0625,
        ];
        for (index, expected) in beats.into_iter().enumerate() {
            assert!((helm_beats_per_cycle(index as f32, 1.0) - expected).abs() < 1e-6);
        }
        assert!((helm_beats_per_cycle(7.0, 2.0) - 1.5).abs() < 1e-6);
        assert!((helm_beats_per_cycle(7.0, 3.0) - 2.0 / 3.0).abs() < 1e-6);
    }

    fn render(params: &HelmiraParams, state: &mut DspState, samples: usize) -> Vec<f32> {
        let mut left = vec![0.0; samples];
        let mut right = vec![0.0; samples];
        let mut outputs = [&mut left[..], &mut right[..]];
        let mut buffer = AudioBuffer::from_slices_checked(&[], &mut outputs, samples);
        state.render_range(
            params,
            &mut buffer,
            0,
            samples,
            TempoContext {
                bpm: FALLBACK_BPM,
                position_beats: None,
            },
        );
        left
    }

    fn routed_params() -> HelmiraParams {
        let params = HelmiraParams::default();
        params.set_plain(2, 0.0);
        params.set_plain(3, 0.0);
        params.set_plain(4, 1.0);
        params.set_plain(10, 0.0);
        params.set_plain(45, 0.0);
        params.set_plain(43, 2.0);
        params.set_plain(44, 2.0);
        params
    }

    #[test]
    fn mono_lfo_empty_routes_keep_dry_mix() {
        fn render_variant(params: &HelmiraParams) -> Vec<f32> {
            let mut state = DspState::new(48_000.0);
            start_note(&mut state, params, 0, 1, 69, 1.0);
            render(params, &mut state, 128)
        }

        let baseline = routed_params();
        let changed = routed_params();
        changed.set_plain(42, -1.0);
        changed.set_plain(43, 18.0);
        changed.set_plain(44, 1.0);
        changed.set_plain(46, 2.0);
        let a = render_variant(&baseline);
        let b = render_variant(&changed);
        assert!(a.iter().zip(b).all(|(x, y)| (x - y).abs() < 1e-6));
    }

    #[test]
    fn mono_lfo_amp_route_changes_level() {
        let params = routed_params();
        params.set_plain(54, f64::from(SRC_MONO_LFO_1));
        params.set_plain(55, f64::from(DST_AMP));
        params.set_plain(56, 1.0);
        let dry_params = routed_params();
        let mut dry = DspState::new(48_000.0);
        let mut routed = DspState::new(48_000.0);
        start_note(&mut dry, &dry_params, 0, 1, 69, 1.0);
        start_note(&mut routed, &params, 0, 1, 69, 1.0);
        let dry = render(&dry_params, &mut dry, 8);
        let wet = render(&params, &mut routed, 8);
        assert!(dry.iter().any(|sample| sample.abs() > 1e-6));
        assert!(wet.iter().zip(dry).any(|(a, b)| (a - b).abs() > 1e-6));
        assert!(wet.iter().all(|sample| sample.is_finite()));
    }

    #[test]
    fn lfo_tempo_sync_hz_differs_from_free() {
        assert!((helm_lfo_hz(1.0, 0.0, 7.0, 120.0) - 1.0).abs() < 1e-6);
        assert!((helm_lfo_hz(1.0, 1.0, 7.0, 120.0) - 2.0).abs() < 1e-6);
    }

    #[test]
    fn synced_lfo_rate_is_bounded_for_extreme_tempo() {
        let settings = LfoSettings {
            waveform: 0.0,
            free_hz: 1.0,
            sync: 3.0,
            tempo: 11.0,
        };
        assert_eq!(bounded_lfo_hz(settings, f32::MAX, 48_000.0), 24_000.0);
        assert_eq!(bounded_lfo_hz(settings, f32::NAN, 48_000.0), 48.0);
    }

    #[test]
    fn mono_lfo_retrigger_resets_on_note_on() {
        let params = routed_params();
        params.set_plain(47, 1.0);
        let mut state = DspState::new(48_000.0);
        start_note(&mut state, &params, 0, 1, 69, 1.0);
        let _ = render(&params, &mut state, 128);
        assert!(state.mono_lfo_1.phase() > 0.0);
        start_note(&mut state, &params, 0, 2, 69, 1.0);
        assert_eq!(state.mono_lfo_1.phase(), 0.0);
    }

    #[test]
    fn poly_lfo_respects_sync_tempo() {
        let params = HelmiraParams::default();
        params.set_plain(40, 1.0);
        params.set_plain(41, 7.0);
        let mut state = DspState::new(48_000.0);
        start_note(&mut state, &params, 0, 1, 69, 1.0);
        let _ = render(&params, &mut state, 1);
        assert!((state.voices[0].poly_lfo.phase() - 2.0 / 48_000.0).abs() < 1e-8);
    }

    #[test]
    fn missing_transport_tempo_uses_120_bpm() {
        let params = HelmiraParams::default();
        let mut state = DspState::new(48_000.0);
        let mut left = [0.0; 1];
        let mut right = [0.0; 1];
        let mut outputs = [&mut left[..], &mut right[..]];
        let mut buffer = AudioBuffer::from_slices_checked(&[], &mut outputs, 1);
        let mut context = ProcessContext::new(48_000.0, 1);
        process(&mut state, &params, &mut buffer, &mut context);
        assert!((state.mono_lfo_1.phase() - 1.0 / 48_000.0).abs() < 1e-8);
    }

    #[test]
    fn mono_lfo_advances_once_with_multiple_voices() {
        let params = routed_params();
        params.set_plain(43, 1.0);
        params.set_plain(47, 0.0);
        let mut state = DspState::new(48_000.0);
        start_note(&mut state, &params, 0, 1, 60, 1.0);
        start_note(&mut state, &params, 1, 2, 64, 1.0);
        let _ = render(&params, &mut state, 64);
        assert!((state.mono_lfo_1.phase() - 64.0 / 48_000.0).abs() < 1e-7);
    }

    #[test]
    fn mono_lfo_sync_playhead_tracks_sample_position() {
        let params = HelmiraParams::default();
        params.set_plain(46, 7.0);
        let mut state = DspState::new(48_000.0);
        let mut left = [0.0; 2];
        let mut right = [0.0; 2];
        let mut outputs = [&mut left[..], &mut right[..]];
        let mut buffer = AudioBuffer::from_slices_checked(&[], &mut outputs, 2);
        let mut context = ProcessContext::new(48_000.0, 2).with_transport(aura::Transport {
            playing: true,
            tempo: Some(120.0),
            position_beats: Some(0.25),
            ..Default::default()
        });
        process(&mut state, &params, &mut buffer, &mut context);
        let expected = 0.25 + 4.0 / 48_000.0;
        assert!((state.mono_lfo_1.phase() - expected).abs() < 1e-7);
    }

    #[test]
    fn mono_lfo_freerun_playhead_uses_free_hz() {
        let params = HelmiraParams::default();
        params.set_plain(45, 0.0); // freerun
        params.set_plain(43, 0.5); // 0.5 Hz
        params.set_plain(47, 2.0); // playhead lock
        let mut state = DspState::new(48_000.0);
        let mut left = [0.0; 2];
        let mut right = [0.0; 2];
        let mut outputs = [&mut left[..], &mut right[..]];
        let mut buffer = AudioBuffer::from_slices_checked(&[], &mut outputs, 2);
        let mut context = ProcessContext::new(48_000.0, 2).with_transport(aura::Transport {
            playing: true,
            tempo: Some(120.0),
            // 0.25 beats @ 120 BPM = 0.125 s → phase 0.125 * 0.5 Hz
            position_beats: Some(0.25),
            ..Default::default()
        });
        process(&mut state, &params, &mut buffer, &mut context);
        // set_phase + next_value lead: last sample locks then advances once.
        let expected = (0.125 + 1.0 / 48_000.0) * 0.5 + 0.5 / 48_000.0;
        assert!((state.mono_lfo_1.phase() - expected as f32).abs() < 1e-6);
    }

    #[test]
    fn mono_lfo_playhead_without_beats_advances_freely() {
        let params = HelmiraParams::default();
        params.set_plain(45, 0.0); // freerun
        params.set_plain(43, 4.0);
        params.set_plain(47, 2.0); // playhead mode, but no beats
        let mut state = DspState::new(48_000.0);
        let mut left = [0.0; 1];
        let mut right = [0.0; 1];
        let mut outputs = [&mut left[..], &mut right[..]];
        let mut buffer = AudioBuffer::from_slices_checked(&[], &mut outputs, 1);
        let mut context = ProcessContext::new(48_000.0, 1).with_transport(aura::Transport {
            tempo: Some(120.0),
            position_beats: None,
            ..Default::default()
        });
        process(&mut state, &params, &mut buffer, &mut context);
        assert!((state.mono_lfo_1.phase() - 4.0 / 48_000.0).abs() < 1e-8);
    }
}

#[cfg(test)]
mod unison_formula_tests {
    use super::{apply_unison_pan, unison_ratio, unison_scale, unison_voice_count};

    #[test]
    fn apply_unison_pan_center_is_full_dual_mono() {
        let (l, r) = apply_unison_pan(
            1.0,
            std::f32::consts::FRAC_1_SQRT_2,
            std::f32::consts::FRAC_1_SQRT_2,
        );
        assert!((l - 1.0).abs() < 1e-6);
        assert!((r - 1.0).abs() < 1e-6);
    }

    #[test]
    fn apply_unison_pan_hard_left_keeps_center_power() {
        let (l, r) = apply_unison_pan(1.0, 1.0, 0.0);
        assert!((l - std::f32::consts::SQRT_2).abs() < 1e-6);
        assert!(r.abs() < 1e-6);
    }

    #[test]
    fn apply_unison_pan_hard_right_keeps_center_power() {
        let (l, r) = apply_unison_pan(0.5, 0.0, 1.0);
        assert!(l.abs() < 1e-6);
        assert!((r - std::f32::consts::FRAC_1_SQRT_2).abs() < 1e-6);
    }

    #[test]
    fn scale_matches_helm_integer_half() {
        assert_eq!(unison_scale(1), 1.0);
        assert!((unison_scale(2) - 1.0 / 2f32.sqrt()).abs() < 1e-6);
        assert!((unison_scale(3) - 1.0 / 2f32.sqrt()).abs() < 1e-6);
        assert!((unison_scale(15) - 1.0 / 8f32.sqrt()).abs() < 1e-6);
    }

    #[test]
    fn ratio_center_and_integer_div_detune() {
        assert_eq!(unison_ratio(0, 5, 100.0, false), 1.0);
        // C: amount = (100 * ((1+1)/2)) / ((5+1)/2) = 100/3, odd v → negative
        let amount = -100.0_f32 / 3.0;
        let expected = 2.0_f32.powf(amount / 1200.0);
        assert!((unison_ratio(1, 5, 100.0, false) - expected).abs() < 1e-6);
        // even v keeps positive amount: (100*((2+1)/2))/((5+1)/2)=100/3
        let expected_even = 2.0_f32.powf((100.0 / 3.0) / 1200.0);
        assert!((unison_ratio(2, 5, 100.0, false) - expected_even).abs() < 1e-6);
        // harmonize adds integer harmonic v on top of cents ratio (v=2 → +2)
        let with_harm = 2.0 + expected_even;
        assert!((unison_ratio(2, 5, 100.0, true) - with_harm).abs() < 1e-6);
    }

    #[test]
    fn voice_count_clamps_and_non_finite() {
        assert_eq!(unison_voice_count(f32::NAN), 1);
        assert_eq!(unison_voice_count(0.0), 1);
        assert_eq!(unison_voice_count(15.4), 15);
        assert_eq!(unison_voice_count(16.0), 15);
        assert_eq!(unison_voice_count(7.6), 8);
    }
}

#[cfg(test)]
mod filter_math_tests {
    use super::*;

    #[test]
    fn resonance_to_q_matches_helm_midpoint() {
        let q = resonance_to_q(0.5);
        assert!((q - 2.828_427).abs() < 1e-3);
        assert!((resonance_to_q(0.0) - 0.5).abs() < 1e-5);
        assert!((resonance_to_q(1.0) - 16.0).abs() < 1e-5);
    }

    #[test]
    fn filter_cutoff_hz_keytrack_and_center() {
        let hz = filter_cutoff_hz(80.0, 1.0, 64, 0.0, 0.0, 0.0, 0.0, 48_000.0);
        let expected = midi_note_hz(80.0);
        assert!((hz - expected).abs() < 1e-3);
        let hz2 = filter_cutoff_hz(80.0, 1.0, 76, 0.0, 0.0, 0.0, 0.0, 48_000.0);
        assert!((hz2 - midi_note_hz(92.0)).abs() < 1e-2);
        assert_eq!(
            filter_cutoff_hz(f32::NAN, 0.0, 64, 0.0, 0.0, 0.0, 0.0, 48_000.0),
            440.0
        );
    }

    #[test]
    fn svf_blend_weights_pure_corners() {
        let (l, b, h) = svf_pass_blend_weights(0.0);
        assert!((l - 1.0).abs() < 1e-6 && b.abs() < 1e-6 && h.abs() < 1e-6);
        let (l, b, h) = svf_pass_blend_weights(1.0);
        assert!(l.abs() < 1e-6 && (b - 1.0).abs() < 1e-6 && h.abs() < 1e-6);
        let (l, b, h) = svf_pass_blend_weights(2.0);
        assert!(l.abs() < 1e-6 && b.abs() < 1e-6 && (h - 1.0).abs() < 1e-6);
    }

    #[test]
    fn svf_mix_matches_helm_weights_and_sanitizes() {
        let out = SvfOutput {
            low_pass: 1.0,
            band_pass: 2.0,
            high_pass: 3.0,
            notch: 0.0,
        };
        assert_eq!(mix_svf_helm(&out, 0.0, 0.0), 1.0);
        assert_eq!(mix_svf_helm(&out, 0.0, 1.0), 2.0);
        assert_eq!(mix_svf_helm(&out, 0.0, 2.0), 3.0);
        assert_eq!(mix_svf_helm(&out, f32::NAN, 1.0), 0.0);
    }

    #[test]
    fn steiner_resonance_maps_ui_onto_aura_max() {
        assert_eq!(steiner_resonance(0.0), 0.0);
        assert_eq!(steiner_resonance(1.0), 1.5);
        assert_eq!(steiner_resonance(0.5), 0.75);
        assert_eq!(steiner_resonance(f32::NAN), 0.0);
        assert_eq!(steiner_resonance(2.0), 1.5);
    }

    #[test]
    fn mix_steiner_lp_jack_matches_process_mode() {
        use aura::dsp::filter::SteinerMode;
        let mut mixed = make_steiner(48_000.0);
        let mut mode = make_steiner(48_000.0);
        let _ = mixed.set_params(1_000.0, 1.5);
        let _ = mode.set_params(1_000.0, 1.5);
        let mut last_mixed = 0.0;
        let mut last_mode = 0.0;
        for _ in 0..64 {
            last_mixed = mix_steiner(&mut mixed, 0.5, 0.0);
            last_mode = mode.process_mode(0.5, SteinerMode::LowPass);
        }
        assert!((last_mixed - last_mode).abs() < 1e-5);
        assert!(last_mixed.is_finite());
    }

    #[test]
    fn soft_clip_tanh_adaa_matches_direct_on_dc() {
        let mut x1 = 0.0;
        // First sample falls back toward endpoint mean; then settle.
        let _ = soft_clip_tanh_adaa(0.5, 2.0, &mut x1);
        let y = soft_clip_tanh_adaa(0.5, 2.0, &mut x1);
        let direct = aura::dsp::dsp_util::soft_clip_tanh(0.5, 2.0);
        assert!((y - direct).abs() < 1e-5, "adaa={y} direct={direct}");
    }

    #[test]
    fn soft_clip_tanh_adaa_handles_tiny_delta_and_nan() {
        let mut x1 = 0.0;
        let y0 = soft_clip_tanh_adaa(1.0, 3.0, &mut x1);
        let y1 = soft_clip_tanh_adaa(1.0 + 1e-8, 3.0, &mut x1);
        let y_nan = soft_clip_tanh_adaa(f32::NAN, 2.0, &mut x1);
        let y_k0 = soft_clip_tanh_adaa(1.0, 0.0, &mut x1);
        assert!(y0.is_finite() && y1.is_finite() && y_nan.is_finite());
        assert_eq!(y_k0, 0.0);
        assert!(y1.abs() <= 1.0 + 1e-3);
    }

    #[test]
    fn soft_clip_tanh_adaa_tracks_slew_without_blowup() {
        let mut x1 = 0.0;
        let mut prev = 0.0;
        for n in 0..256 {
            let x = (n as f32 * 0.37).sin() * 3.0;
            let y = soft_clip_tanh_adaa(x, 4.0, &mut x1);
            assert!(y.is_finite(), "n={n}");
            assert!(y.abs() <= 1.05, "n={n} y={y}");
            assert!((y - prev).abs() < 2.0, "n={n} jump {}", (y - prev).abs());
            prev = y;
        }
    }
}

#[cfg(test)]
mod stutter_tests {
    use super::*;

    #[test]
    fn stutter_process_stays_finite_at_extremes() {
        let mut stutter = StutterState::new();
        for (stutter_hz, resample_hz, sample_rate) in [
            (f32::MIN_POSITIVE, f32::MIN_POSITIVE, 48_000.0),
            (f32::MAX, f32::MAX, 48_000.0),
            (f32::NAN, f32::INFINITY, f32::NAN),
        ] {
            for _ in 0..128 {
                let output = stutter.process_sample(0.5, stutter_hz, resample_hz, 1.0, sample_rate);
                assert!(output.is_finite());
            }
        }
    }

    #[test]
    fn max_stutter_capture_and_resample_period_are_capped_at_48k_samples() {
        let mut stutter = StutterState::new();
        for _ in 0..48_000 {
            let _ = stutter.process_sample(0.5, 1.0, 0.5, 0.0, 96_000.0);
        }
        assert_eq!(stutter.memory_len, 48_000);
        assert_eq!(stutter.resample_countdown, 0);
        assert!(!stutter.resampling);
    }
}

#[cfg(test)]
mod stereo_voice_fx_tests {
    use super::*;

    #[test]
    fn stereo_formant_never_crossfeeds_channels() {
        for sr in [44_100.0, 48_000.0, 96_000.0] {
            for (x, y) in [(0.0, 0.0), (1.0, 0.0), (0.0, 1.0), (1.0, 1.0), (0.5, 0.5)] {
                for active in 0..2 {
                    let mut voice = Voice::new(sr, 0);
                    let mut energy = 0.0;
                    for frame in 0..512 {
                        let mut input = [0.0; 2];
                        input[active] = if frame == 0 { 1.0 } else { 0.0 };
                        let output = voice.process_formant(input, x, y, sr);
                        assert_eq!(output[1 - active], 0.0, "channel state leaked");
                        assert!(output[active].is_finite());
                        energy += output[active] * output[active];
                    }
                    assert!(energy > 1e-6);
                }
            }
        }
    }

    #[test]
    fn stereo_formant_matches_the_previous_mono_bank() {
        for sr in [44_100.0, 48_000.0, 96_000.0] {
            for (x, y) in [(0.0, 0.0), (1.0, 0.0), (0.0, 1.0), (1.0, 1.0), (0.5, 0.5)] {
                let mut voice = Voice::new(sr, 0);
                // Reference: the former single three-band bank and its gain law.
                let params = formant_corner_params(x, y);
                let mut mono: [BiquadFilter; 3] = std::array::from_fn(|band| {
                    let frequency = params[band].0.min(sr * 0.49).max(0.1);
                    let q = (frequency / params[band].1).clamp(0.1, 64.0);
                    BiquadFilter::new(FilterType::BandPass, sr, frequency, q).unwrap()
                });
                let gains: [f32; 3] = std::array::from_fn(|band| {
                    let frequency = params[band].0.min(sr * 0.49).max(0.1);
                    params[band].2 * (frequency / params[band].1).clamp(0.1, 64.0).sqrt() * 2.25
                });
                for frame in 0..512 {
                    let input = (frame as f32 * 0.071).sin() * 0.4;
                    let expected: f32 = mono
                        .iter_mut()
                        .zip(gains)
                        .map(|(filter, gain)| filter.process_sample(input) * gain)
                        .sum();
                    let actual = voice.process_formant([input; 2], x, y, sr);
                    for value in actual {
                        assert!((value - expected).abs() <= 1e-6 * expected.abs().max(1.0));
                    }
                }
            }
        }
    }

    #[test]
    fn stereo_stutter_has_independent_capture_with_shared_timing_and_mono_behavior() {
        for sr in [44_100.0, 48_000.0, 96_000.0] {
            for softness in [0.0, 0.25, 1.0] {
                let mut voice = Voice::new(sr, 0);
                let mut mono = StutterState::new();
                let mut energy = 0.0;
                for frame in 0..2048 {
                    let input = (frame as f32 * 0.071).sin() * 0.4;
                    let expected = mono.process_sample(input, 128.0, 8.0, softness, sr);
                    let output = voice.process_stutter([input, 0.0], 128.0, 8.0, softness, sr);
                    assert_eq!(output, [expected, 0.0]);
                    assert_eq!(voice.stutter[0].offset, voice.stutter[1].offset);
                    assert_eq!(voice.stutter[0].memory_len, voice.stutter[1].memory_len);
                    assert_eq!(
                        voice.stutter[0].resample_countdown,
                        voice.stutter[1].resample_countdown
                    );
                    energy += output[0] * output[0];
                }
                assert!(energy > 1e-6);
                voice.reset_stutter_and_formant();
                mono.clear();
                for frame in 0..2048 {
                    let input = (frame as f32 * 0.053).cos() * 0.4;
                    let expected = mono.process_sample(input, 128.0, 8.0, softness, sr);
                    let output = voice.process_stutter([0.0, input], 128.0, 8.0, softness, sr);
                    assert_eq!(output, [0.0, expected]);
                }
            }
        }
    }

    #[test]
    fn stereo_voice_fx_reset_discards_both_captures_and_filter_tails() {
        let mut voice = Voice::new(48_000.0, 0);
        for _ in 0..2048 {
            let stutter = voice.process_stutter([1.0, -0.5], 128.0, 8.0, 0.25, 48_000.0);
            voice.process_formant(stutter, 0.2, 0.8, 48_000.0);
        }
        voice.reset_stutter_and_formant();
        for _ in 0..2048 {
            let stutter = voice.process_stutter([0.0; 2], 128.0, 8.0, 0.25, 48_000.0);
            assert_eq!(stutter, [0.0; 2], "stale capture survived reset");
            assert_eq!(voice.process_formant(stutter, 0.2, 0.8, 48_000.0), [0.0; 2]);
        }
    }

    #[test]
    fn stereo_voice_fx_sample_rate_reset_matches_fresh_state() {
        fn render(state: &mut DspState, params: &HelmiraParams) -> [Vec<f32>; 2] {
            let mut left = vec![0.0; 2048];
            let mut right = vec![0.0; 2048];
            let mut outputs = [&mut left[..], &mut right[..]];
            let mut buffer = AudioBuffer::from_slices_checked(&[], &mut outputs, 2048);
            state.render_range(
                params,
                &mut buffer,
                0,
                2048,
                TempoContext {
                    bpm: 120.0,
                    position_beats: None,
                },
            );
            [left, right]
        }
        let params = HelmiraParams::default();
        for (id, value) in [
            (2, 0.0),
            (3, 0.0),
            (4, 1.0),
            (6, 0.7),
            (9, 4.0),
            (10, 0.0),
            (22, 3.0),
            (23, 60.0),
            (175, 1.0),
            (150, 1.0),
            (151, 7.0),
            (154, 0.0),
            (157, 0.25),
            (158, 1.0),
            (159, 0.2),
            (160, 0.8),
        ] {
            params.set_plain(id, value);
        }
        for sr in [44_100.0, 48_000.0, 96_000.0] {
            let mut reused = DspState::new(48_000.0);
            start_note(&mut reused, &params, 0, 1, 60, 1.0);
            let _ = render(&mut reused, &params);
            reused.reset_with_params(sr, &params);
            start_note(&mut reused, &params, 0, 2, 60, 1.0);
            let actual = render(&mut reused, &params);
            let mut fresh = DspState::new(sr);
            start_note(&mut fresh, &params, 0, 2, 60, 1.0);
            let expected = render(&mut fresh, &params);
            for channel in 0..2 {
                assert!(expected[channel].iter().any(|v| v.abs() > 1e-5));
                for (a, b) in actual[channel].iter().zip(&expected[channel]) {
                    assert!(
                        a.is_finite() && (a - b).abs() < 1e-6,
                        "reset mismatch at {sr} Hz"
                    );
                }
            }
        }
    }
}

#[cfg(test)]
mod formant_tests {
    use super::*;
    use aura::dsp::synth::formant::Vowel;

    #[test]
    fn formant_corner_params_match_locked_vowels_and_stay_finite() {
        let corners = [
            ((0.0, 0.0), Vowel::A),
            ((1.0, 0.0), Vowel::E),
            ((0.0, 1.0), Vowel::O),
            ((1.0, 1.0), Vowel::I),
        ];
        for ((x, y), vowel) in corners {
            assert_eq!(formant_corner_params(x, y), vowel.formants());
        }
        for (x, y) in [(0.0, 0.0), (1.0, 0.0), (0.0, 1.0), (1.0, 1.0), (0.5, 0.5)] {
            for (frequency, bandwidth, amplitude) in formant_corner_params(x, y) {
                assert!(frequency.is_finite() && frequency > 0.0);
                assert!(bandwidth.is_finite() && bandwidth > 0.0);
                assert!(amplitude.is_finite() && amplitude >= 0.0);
            }
        }
    }
}

#[cfg(test)]
mod dc_blocker_tests {
    use super::*;

    #[test]
    fn dc_removes_constant_offset() {
        let mut samples = [1.0_f32; 4_000];
        let mut outputs = [&mut samples[..]];
        let mut buffer = AudioBuffer::from_slices_checked(&[], &mut outputs, 4_000);
        apply_dc(
            &mut buffer,
            0..4_000,
            &mut DcBlocker::new(),
            &mut DcBlocker::new(),
        );
        assert!(samples[3_999].abs() < 1e-5);
    }

    #[test]
    fn apply_dc_snaps_exact_zero_after_offset() {
        let mut samples = [1.0_f32, 0.0, 0.25, f32::NAN, 0.0];
        let mut outputs = [&mut samples[..]];
        let mut buffer = AudioBuffer::from_slices_checked(&[], &mut outputs, 5);
        apply_dc(
            &mut buffer,
            0..5,
            &mut DcBlocker::new(),
            &mut DcBlocker::new(),
        );
        assert_eq!(samples, [1.0, 0.0, 0.25, 0.0, 0.0]);
    }
}

#[cfg(test)]
mod velocity_route_tests {
    use super::*;

    #[test]
    fn user_routes_accept_src_velocity() {
        let params = HelmiraParams::default();
        params.set_plain(54, 9.0);
        params.set_plain(55, f64::from(DST_AMP));
        params.set_plain(56, 1.0);
        let mut routes = ModRouteTable::new();

        rebuild_user_routes(&params, &mut routes);

        assert_eq!(routes.len(), 1);
    }
}

#[cfg(test)]
mod param_mod_tests {
    use super::*;

    fn mod_event(note_id: i32, key: i16, param_id: u32, amount: f64) -> NoteEvent {
        NoteEvent {
            sample_offset: 0,
            note_id,
            port_index: 0,
            channel: 0,
            key,
            kind: NoteEventKind::ParamMod { param_id, amount },
        }
    }

    #[test]
    fn param_mod_clears_on_retrigger() {
        let params = HelmiraParams::default();
        let mut state = DspState::new(48_000.0);
        start_note(&mut state, &params, 0, 1, 60, 1.0);
        apply_event(&mut state, &params, mod_event(1, 60, 143, 0.5));
        apply_event(&mut state, &params, mod_event(1, 60, 6, 0.25));
        apply_event(&mut state, &params, mod_event(1, 60, 10, 0.25));
        apply_event(&mut state, &params, mod_event(1, 60, 36, 12.0));
        apply_event(&mut state, &params, mod_event(1, 60, 146, 0.5));
        apply_event(&mut state, &params, mod_event(1, 60, 37, 0.25));
        apply_event(&mut state, &params, mod_event(1, 60, 38, 8.0));
        assert_eq!(state.voices[0].pn_cutoff_mod, 32.0);
        assert_eq!(state.voices[0].pn_osc1_vol_mod, 0.25);
        assert_eq!(state.voices[0].pn_osc2_vol_mod, 0.25);
        assert_eq!(state.voices[0].pn_fil_env_depth_mod, 12.0);
        assert_eq!(state.voices[0].pn_blend_mod, 1.0);
        assert_eq!(state.voices[0].pn_poly_lfo_amp_mod, 0.25);
        assert_eq!(state.voices[0].pn_poly_lfo_freq_mod, 8.0);

        start_note(&mut state, &params, 0, 1, 60, 1.0);
        assert_eq!(state.voices[0].pn_amp_mod, 0.0);
        assert_eq!(state.voices[0].pn_pitch_mod, 0.0);
        assert_eq!(state.voices[0].pn_cutoff_mod, 0.0);
        assert_eq!(state.voices[0].pn_osc1_vol_mod, 0.0);
        assert_eq!(state.voices[0].pn_osc2_vol_mod, 0.0);
        assert_eq!(state.voices[0].pn_fil_env_depth_mod, 0.0);
        assert_eq!(state.voices[0].pn_res_mod, 0.0);
        assert_eq!(state.voices[0].pn_drive_mod, 0.0);
        assert_eq!(state.voices[0].pn_blend_mod, 0.0);
        assert_eq!(state.voices[0].pn_poly_lfo_amp_mod, 0.0);
        assert_eq!(state.voices[0].pn_poly_lfo_freq_mod, 0.0);
    }

    #[test]
    fn expression_defaults_restore_on_retrigger() {
        let params = HelmiraParams::default();
        let mut state = DspState::new(48_000.0);
        start_note(&mut state, &params, 0, 1, 60, 1.0);
        for (id, value) in [
            (NoteExpression::Vibrato, 1.0),
            (NoteExpression::Brightness, 1.0),
            (NoteExpression::Expression, 0.0),
        ] {
            apply_event(
                &mut state,
                &params,
                NoteEvent {
                    sample_offset: 0,
                    note_id: 1,
                    port_index: 0,
                    channel: 0,
                    key: 60,
                    kind: NoteEventKind::Expression { id, value },
                },
            );
        }
        assert_eq!(state.voices[0].vibrato, 2.0);
        assert_eq!(state.voices[0].brightness, 48.0);
        assert_eq!(state.voices[0].expression, 0.0);

        start_note(&mut state, &params, 0, 1, 60, 1.0);

        assert_eq!(state.voices[0].vibrato, 0.0);
        assert_eq!(state.voices[0].brightness, 0.0);
        assert_eq!(state.voices[0].expression, 1.0);
    }

    #[test]
    fn param_mod_matches_only_note_id_and_key() {
        let params = HelmiraParams::default();
        let mut state = DspState::new(48_000.0);
        start_note(&mut state, &params, 0, 1, 60, 1.0);
        start_note(&mut state, &params, 1, 2, 64, 1.0);
        apply_event(&mut state, &params, mod_event(1, 60, 143, 0.5));

        assert_eq!(state.voices[0].pn_cutoff_mod, 32.0);
        assert_eq!(state.voices[1].pn_cutoff_mod, 0.0);
    }

    #[test]
    fn param_mod_applies_on_arp_owned_voice() {
        // Regression: process_arp_notes must forward ParamMod like Expression.
        let params = HelmiraParams::default();
        let mut state = DspState::new(48_000.0);
        start_note(&mut state, &params, 0, 99, 60, 1.0);
        state.voices[0].arp_owned = true;
        apply_event(&mut state, &params, mod_event(99, 60, 143, 0.25));
        assert_eq!(state.voices[0].pn_cutoff_mod, 16.0);
    }
}

#[cfg(test)]
mod waveform_mapping_tests {
    use super::*;

    #[test]
    fn helm_osc_and_lfo_indices_map_to_their_shapes() {
        assert_eq!(helm_waveform(3.0), Waveform::SawDown);
        assert_eq!(helm_waveform(4.0), Waveform::Saw);
        assert_eq!(helm_waveform(5.0), Waveform::Step3);
        assert_eq!(helm_waveform(7.0), Waveform::Step8);
        assert_eq!(helm_waveform(8.0), Waveform::Pyramid3);
        assert_eq!(helm_waveform(10.0), Waveform::Pyramid9);
        assert_eq!(helm_waveform(12.0), Waveform::Pulse);
        assert_eq!(poly_lfo_shape(11.0), LfoShape::SampleAndHold);
        assert_eq!(poly_lfo_shape(12.0), LfoShape::SampleAndGlide);
    }

    #[test]
    fn pulse_wave_is_distinct_from_square() {
        let mut square = Oscillator::from_host(Waveform::Square, 220.0, 48_000.0);
        square.set_phase(0.375);
        let mut osc = square.clone();
        apply_osc_wave(&mut osc, 48_000.0, 12.0);
        assert_eq!(osc.waveform(), Waveform::Pulse);
        assert_eq!(osc.pulse_width(), 0.25);
        assert!(square.sample_offset(0.0) > 0.9);
        assert!(osc.sample_offset(0.0) < -0.9);
    }
}

#[cfg(test)]
mod mono_floor_tests {
    use super::*;

    #[test]
    fn low_side_is_collapsed_while_high_side_survives() {
        let mut floor = MonoFloor::new(48_000.0);
        let mut low_energy = 0.0;
        let mut high_energy = 0.0;
        for n in 0..48_000 {
            let t = n as f32 / 48_000.0;
            let side = (std::f32::consts::TAU * 60.0 * t).sin()
                + (std::f32::consts::TAU * 2_000.0 * t).sin();
            let (l, r) = floor.process(side, -side, 120.0);
            if n >= 24_000 {
                low_energy += (l - r) * (std::f32::consts::TAU * 60.0 * t).sin();
                high_energy += (l - r) * (std::f32::consts::TAU * 2_000.0 * t).sin();
            }
        }
        assert!(high_energy > low_energy * 2.0);
    }

    #[test]
    fn zero_floor_is_exact_bypass() {
        let mut floor = MonoFloor::new(48_000.0);
        assert_eq!(floor.process(0.25, -0.5, 0.0), (0.25, -0.5));
    }
}

#[cfg(test)]
mod noise_tests {
    use super::*;

    #[test]
    fn only_selected_noise_color_advances_rng() {
        let sample_rate = 48_000.0;
        let base = noise_base_seed(0);
        let mut noises = make_noises(sample_rate, base);
        let mut expected_pink = Oscillator::from_host_with_seed(
            Waveform::PinkNoise,
            FALLBACK_HZ,
            sample_rate,
            base ^ 0x9E37_79B9,
        );
        let mut expected_brown = Oscillator::from_host_with_seed(
            Waveform::BrownNoise,
            FALLBACK_HZ,
            sample_rate,
            base.wrapping_add(0x85EB_CA6B),
        );

        for _ in 0..32 {
            let _ = next_noise_sample(&mut noises, 0);
        }

        assert_eq!(
            noises[1].next_sample().to_bits(),
            expected_pink.next_sample().to_bits()
        );
        assert_eq!(
            noises[2].next_sample().to_bits(),
            expected_brown.next_sample().to_bits()
        );
    }

    #[test]
    fn noise_color_switch_is_hard_and_changes_output() {
        let sample_rate = 48_000.0;
        let mut noises = make_noises(sample_rate, noise_base_seed(0));
        let white = next_noise_sample(&mut noises, 0);
        let pink = next_noise_sample(&mut noises, 1);
        assert!(white.is_finite() && pink.is_finite());
        assert_ne!(white.to_bits(), pink.to_bits());
    }

    #[test]
    fn mid_note_color_switch_uses_first_inactive_stream_sample() {
        let params = HelmiraParams::default();
        params.set_plain(2, 0.0);
        params.set_plain(3, 0.0);
        params.set_plain(4, 1.0);
        params.set_plain(6, 0.0);
        params.set_plain(10, 0.0);
        params.set_plain(14, 0.0);
        params.set_plain(17, 1.0);
        let mut state = DspState::new(48_000.0);
        start_note(&mut state, &params, 0, 1, 69, 1.0);
        let mut left = [0.0; 9];
        let mut right = [0.0; 9];
        let mut outputs = [&mut left[..], &mut right[..]];
        let mut buffer = AudioBuffer::from_slices_checked(&[], &mut outputs, 9);
        let clock = TempoContext {
            bpm: FALLBACK_BPM,
            position_beats: None,
        };

        state.render_range(&params, &mut buffer, 0, 8, clock);
        let mut inactive_pink = state.voices[0].noise[1].clone();
        let mut expected_pink = Oscillator::from_host_with_seed(
            Waveform::PinkNoise,
            FALLBACK_HZ,
            48_000.0,
            noise_base_seed(0) ^ 0x9E37_79B9,
        );
        assert_eq!(
            inactive_pink.next_sample().to_bits(),
            expected_pink.next_sample().to_bits()
        );

        params.set_plain(190, 1.0);
        state.render_range(&params, &mut buffer, 8, 9, clock);
        assert_ne!(left[0].to_bits(), left[8].to_bits());
        let mut actual_next = state.voices[0].noise[1].clone();
        let mut expected_next = Oscillator::from_host_with_seed(
            Waveform::PinkNoise,
            FALLBACK_HZ,
            48_000.0,
            noise_base_seed(0) ^ 0x9E37_79B9,
        );
        let _ = expected_next.next_sample();
        assert_eq!(
            actual_next.next_sample().to_bits(),
            expected_next.next_sample().to_bits()
        );
    }
}

#[cfg(test)]
mod block_controls_tests {
    use super::*;

    #[test]
    fn captures_values_used_across_render_samples() {
        let params = HelmiraParams::default();
        let controls = BlockControls::capture(&params);

        assert_eq!(controls.cutoff, params.cutoff.value());
        assert_eq!(controls.filter_on, params.filter_on.value() >= 0.5);
        assert_eq!(controls.formant_x, params.formant_x.value());
        assert_eq!(
            controls.poly_lfo_amplitude,
            params.poly_lfo_amplitude.value()
        );
    }

    #[test]
    fn lfo_cache_marks_only_changed_settings_dirty() {
        let mut cache = LfoCache::default();
        assert!(cache.update(LfoShape::Sine, 2.0));
        assert!(!cache.update(LfoShape::Sine, 2.0));
        assert!(cache.update(LfoShape::Triangle, 2.0));
        assert!(cache.update(LfoShape::Triangle, 3.0));
    }
}

#[cfg(test)]
mod shelf_gain_map_tests {
    use super::shelf_gain_db_from_resonance;

    #[test]
    fn shelf_gain_maps_resonance_to_helm_db_range() {
        assert!((shelf_gain_db_from_resonance(0.0) - (-24.0)).abs() < 1e-5);
        assert!((shelf_gain_db_from_resonance(0.5) - 0.0).abs() < 1e-5);
        assert!((shelf_gain_db_from_resonance(1.0) - 24.0).abs() < 1e-5);
        assert!((shelf_gain_db_from_resonance(f32::NAN) - 0.0).abs() < 1e-5);
    }
}

#[cfg(test)]
mod filter_cache_tests {
    use super::*;

    fn render_filter(params: &HelmiraParams, frames: usize) -> Vec<f32> {
        params.set_plain(2, 0.0);
        params.set_plain(3, 0.0);
        params.set_plain(4, 1.0);
        params.set_plain(10, 0.0);
        params.set_plain(142, 1.0);
        params.set_plain(143, 64.0);
        params.set_plain(144, 0.35);
        params.set_plain(146, 0.5);
        params.set_plain(147, 0.0);
        params.set_plain(148, 0.0);
        let mut state = DspState::new(48_000.0);
        start_note(&mut state, params, 0, 1, 69, 1.0);
        let mut left = vec![0.0; frames];
        let mut outputs = [&mut left[..]];
        let mut buffer = AudioBuffer::from_slices_checked(&[], &mut outputs, frames);
        state.render_range(
            params,
            &mut buffer,
            0,
            frames,
            TempoContext {
                bpm: FALLBACK_BPM,
                position_beats: None,
            },
        );
        left
    }

    #[test]
    fn filter_coeff_cache_tracks_threshold_and_discrete_changes() {
        let mut cache = FilterCoeffCache::default();
        let input = |cutoff, style| FilterCoeffInput {
            cutoff,
            q: 0.7,
            drive_db: 0.0,
            style,
            shelf: 0,
            tanh_on: false,
            blend: 0.5,
        };
        assert!(cache.update(input(1_000.0, 0)));
        assert!(!cache.update(input(1_000.0, 0)));
        assert!(!cache.update(input(1_000.000_05, 0)));
        assert!(cache.update(input(1_000.000_1, 0)));
        assert!(cache.update(input(1_000.000_1, 1)));
    }

    #[test]
    fn formant_cache_refreshes_when_coordinates_move() {
        let mut cache = FormantCache::default();
        assert!(cache.update(0.25, 0.75));
        assert!(!cache.update(0.25, 0.75));
        assert!(!cache.update(0.250_000_5, 0.75));
        assert!(cache.update(0.250_001_1, 0.75));
    }

    #[test]
    fn static_filter_held_note_renders_finite_nonzero_audio() {
        let samples = render_filter(&HelmiraParams::default(), 256);
        assert!(samples.iter().all(|sample| sample.is_finite()));
        assert!(samples.iter().any(|sample| sample.abs() > 1e-6));
    }

    #[test]
    fn modulating_cutoff_still_changes_output() {
        let static_params = HelmiraParams::default();
        let moving_params = HelmiraParams::default();
        moving_params.set_plain(38, 20.0);
        moving_params.set_plain(40, 0.0);
        moving_params.set_plain(54, f64::from(SRC_POLY_LFO));
        moving_params.set_plain(55, f64::from(DST_FIL_CUTOFF));
        moving_params.set_plain(56, 1.0);
        let static_audio = render_filter(&static_params, 4_800);
        let moving = render_filter(&moving_params, 4_800);
        assert!(moving.iter().all(|sample| sample.is_finite()));
        assert!(
            static_audio
                .iter()
                .zip(moving)
                .any(|(a, b)| (a - b).abs() > 1e-6)
        );
    }
}

#[cfg(test)]
mod control_smoothing_tests {
    use super::*;

    #[test]
    fn base_controls_snap_initially_then_ramp_at_equal_time_across_sample_rates() {
        for sr in [8000.0, 48000.0, 192000.0] {
            let params = HelmiraParams::default();
            let mut controls = BlockControls::capture(&params);
            let mut smooth = ControlSmoothing::new(sr);
            let initial = smooth.next(controls);
            assert_eq!(initial.cutoff, controls.cutoff);
            assert_eq!(initial.spread1, controls.spread1);
            controls.cutoff += 12.0;
            controls.resonance += 0.4;
            controls.filter_drive += 12.0;
            controls.filter_blend += 1.0;
            controls.spread1 = 1.0;
            controls.spread2 = 1.0;
            let first = smooth.next(controls);
            assert!(first.spread1 > 0.0 && first.spread1 < 0.03);
            assert!(first.cutoff > initial.cutoff && first.cutoff < controls.cutoff);
            assert!(first.resonance > initial.resonance && first.resonance < controls.resonance);
            assert!(
                first.filter_drive > initial.filter_drive
                    && first.filter_drive < controls.filter_drive
            );
            assert!(
                first.filter_blend > initial.filter_blend
                    && first.filter_blend < controls.filter_blend
            );
            let mut value = first;
            for _ in 1..(sr * 0.005) as usize {
                value = smooth.next(controls);
            }
            assert!((value.spread1 - (1.0 - (-1.0_f32).exp())).abs() < 0.001);
            assert_eq!(value.spread1, value.spread2);
        }
    }

    #[test]
    fn smoother_reaches_exact_target_so_pan_cache_can_stop_rebuilding() {
        let params = HelmiraParams::default();
        let mut controls = BlockControls::capture(&params);
        let mut smooth = ControlSmoothing::new(48000.0);
        let _ = smooth.next(controls);
        controls.spread1 = 1.0;
        controls.cutoff = 127.0;
        let mut value = controls;
        for _ in 0..48000 {
            value = smooth.next(controls);
        }
        assert_eq!(value.spread1, 1.0);
        assert_eq!(value.cutoff, 127.0);
    }

    #[test]
    fn render_smoothing_is_partition_and_polyphony_independent_and_reset_snaps() {
        fn render(state: &mut DspState, params: &HelmiraParams, frames: usize) {
            let mut l = vec![0.0; frames];
            let mut r = vec![0.0; frames];
            let mut outputs = [&mut l[..], &mut r[..]];
            let mut buffer = AudioBuffer::from_slices_checked(&[], &mut outputs, frames);
            state.render_range(
                params,
                &mut buffer,
                0,
                frames,
                TempoContext {
                    bpm: 120.0,
                    position_beats: None,
                },
            );
        }
        let params = HelmiraParams::default();
        let mut single = DspState::new(48000.0);
        let mut poly = DspState::new(48000.0);
        start_note(&mut single, &params, 0, 1, 60, 1.0);
        for key in 60..64 {
            start_note(&mut poly, &params, 0, i32::from(key), key, 1.0);
        }
        render(&mut single, &params, 1);
        render(&mut poly, &params, 1);
        params.set_plain(175, 1.0);
        params.set_plain(143, 127.0);
        render(&mut single, &params, 240);
        for _ in 0..15 {
            render(&mut poly, &params, 16);
        }
        assert_eq!(
            single.control_smoothing.values[4].current(),
            poly.control_smoothing.values[4].current()
        );
        assert_eq!(
            single.control_smoothing.values[0].current(),
            poly.control_smoothing.values[0].current()
        );
        assert!(single.control_smoothing.values[4].current() < 1.0);
        single.reset(96000.0);
        render(&mut single, &params, 1);
        assert_eq!(single.control_smoothing.values[4].current(), 1.0);
        assert_eq!(single.control_smoothing.values[0].current(), 127.0);
        for voice in &single.voices {
            for filter in &voice.filter {
                assert_eq!(filter.sample_rate(), 96000.0);
            }
        }
    }

    #[test]
    fn linear_filter_on_runs_at_host_rate() {
        let params = HelmiraParams::default();
        params.set_plain(142, 1.0);
        params.set_plain(186, 0.0);
        params.set_plain(148, 0.0);
        params.set_plain(207, 0.0);
        let mut state = DspState::new(48000.0);
        start_note(&mut state, &params, 0, 1, 60, 1.0);
        render_smoothing_probe(&mut state, &params, 8);
        assert_eq!(state.voices[0].filter[0].sample_rate(), 48000.0);
    }

    #[test]
    fn tanh_and_moog_stay_at_host_rate() {
        let params = HelmiraParams::default();
        params.set_plain(142, 1.0);
        params.set_plain(186, 1.0);
        let mut state = DspState::new(48000.0);
        start_note(&mut state, &params, 0, 1, 60, 1.0);
        render_smoothing_probe(&mut state, &params, 8);
        assert_eq!(state.voices[0].filter[0].sample_rate(), 48000.0);

        params.set_plain(186, 0.0);
        params.set_plain(207, 1.0);
        render_smoothing_probe(&mut state, &params, 8);
        // AURA Moog ADAA keeps host rate; no OS retarget.
        assert_eq!(state.voices[0].filter[0].sample_rate(), 48000.0);
    }

    #[test]
    fn tanh_toggle_keeps_host_rate_after_adaa() {
        let params = HelmiraParams::default();
        params.set_plain(142, 1.0);
        let mut state = DspState::new(48000.0);
        start_note(&mut state, &params, 0, 1, 60, 1.0);
        render_smoothing_probe(&mut state, &params, 8);
        assert_eq!(state.voices[0].filter[0].sample_rate(), 48000.0);
        params.set_plain(186, 1.0);
        render_smoothing_probe(&mut state, &params, 8);
        assert_eq!(state.voices[0].filter[0].sample_rate(), 48000.0);
        params.set_plain(186, 0.0);
        render_smoothing_probe(&mut state, &params, 8);
        assert_eq!(state.voices[0].filter[0].sample_rate(), 48000.0);
    }

    fn render_smoothing_probe(state: &mut DspState, params: &HelmiraParams, frames: usize) {
        let mut l = vec![0.0; frames];
        let mut r = vec![0.0; frames];
        let mut outputs = [&mut l[..], &mut r[..]];
        let mut buffer = AudioBuffer::from_slices_checked(&[], &mut outputs, frames);
        state.render_range(
            params,
            &mut buffer,
            0,
            frames,
            TempoContext {
                bpm: 120.0,
                position_beats: None,
            },
        );
    }

    #[test]
    fn invalid_targets_leave_smoothing_finite_and_reinitialize_snaps() {
        let params = HelmiraParams::default();
        let mut controls = BlockControls::capture(&params);
        controls.spread1 = f32::NAN;
        let mut smooth = ControlSmoothing::new(48000.0);
        assert_eq!(smooth.next(controls).spread1, 0.0);
        controls.spread1 = 1.0;
        let mut reset = ControlSmoothing::new(96000.0);
        assert_eq!(reset.next(controls).spread1, 1.0);
    }
}

#[cfg(test)]
mod pan_table_tests {
    use super::*;

    #[test]
    fn unison_fundamental_center_and_detune_pairs_mirror() {
        for count in (1..=MAX_UNISON).step_by(2) {
            let spatial = unison_pan_table(count, 1.0);
            let table: [(f32, f32); MAX_UNISON] =
                std::array::from_fn(|i| spatial[unison_pan_index(i.min(count - 1), count)]);
            assert!((table[0].0 - table[0].1).abs() < 1e-6, "count {count}");
            for i in (1..count.saturating_sub(1)).step_by(2) {
                assert!((table[i].0 - table[i + 1].1).abs() < 1e-6);
                assert!((table[i].1 - table[i + 1].0).abs() < 1e-6);
            }
        }
    }

    #[test]
    fn spread_pan_keeps_power_and_mono_center_level() {
        for spread in [0.0, 0.25, 0.5, 1.0] {
            for (l, r) in unison_pan_table(7, spread).iter().take(7) {
                let (l, r) = apply_unison_pan(1.0, *l, *r);
                assert!((l * l + r * r - 2.0).abs() < 1e-5);
            }
        }
    }

    #[test]
    fn even_unison_positions_form_permutation_with_mirrored_inner_lanes() {
        for count in (2..=MAX_UNISON).step_by(2) {
            let mut seen = [false; MAX_UNISON];
            for lane in 0..count {
                let position = unison_pan_index(lane, count);
                assert!(position < count && !seen[position]);
                seen[position] = true;
            }
            let table = unison_pan_table(count, 1.0);
            let root = table[unison_pan_index(0, count)];
            let last = table[unison_pan_index(count - 1, count)];
            assert!((root.0 - last.1).abs() < 1e-6);
            assert!((root.1 - last.0).abs() < 1e-6);
        }
    }

    #[test]
    fn pan_table_matches_aura_gains_for_active_lanes() {
        let voices = 5;
        let spread = 0.75;
        let table = unison_pan_table(voices, spread);
        for (index, gains) in table.iter().take(voices).enumerate() {
            let expected = unison_voice_pan_gains(index, voices, spread, PanLaw::EqualPower);
            assert_eq!(gains.0.to_bits(), expected.left.to_bits());
            assert_eq!(gains.1.to_bits(), expected.right.to_bits());
        }
        assert_eq!(table[voices], (0.0, 0.0));
    }
}

#[cfg(test)]
mod pitch_hz_tests {
    use super::*;

    #[test]
    fn zero_pitch_mods_return_unity_multipliers() {
        assert_eq!(pitch_hz_muls(0.0, 0.0, 0.0), (1.0, 1.0, 1.0));
        assert_eq!(pitch_hz_muls(0.0, 1e-13, -1e-13), (1.0, 1.0, 1.0));
    }

    #[test]
    fn nonzero_pitch_routes_keep_independent_oscillator_shifts() {
        let (pitch, osc1, osc2) = pitch_hz_muls(0.0, 12.0, -12.0);
        assert_eq!(pitch, 1.0);
        assert_eq!(osc1, 2.0);
        assert_eq!(osc2, 0.5);
    }
}

#[cfg(test)]
mod output_metrics_tests {
    use super::*;
    use std::sync::atomic::Ordering;

    #[test]
    fn stereo_metrics_track_peaks_and_scope_from_final_bus_samples() {
        let params = HelmiraParams::default();
        let mut state = DspState::new(48_000.0);
        let mut left = [0.0; 17];
        let mut right = [0.0; 17];
        left[0] = 0.25;
        right[0] = -0.5;
        left[16] = -0.75;
        right[16] = 0.25;
        let mut outputs = [&mut left[..], &mut right[..]];
        let mut buffer = AudioBuffer::from_slices_checked(&[], &mut outputs, 17);

        state.publish_output_metrics(&params, &mut buffer, 0, 17);

        assert_eq!(
            f32::from_bits(params.output_peak_l.load(Ordering::Relaxed)),
            0.75
        );
        assert_eq!(
            f32::from_bits(params.output_peak_r.load(Ordering::Relaxed)),
            0.5
        );
        let tap = params.output_tap.drain();
        assert_eq!(tap.len(), 2);
        assert_eq!(tap[0].to_bits(), (-0.125_f32).to_bits());
        assert_eq!(tap[1].to_bits(), (-0.25_f32).to_bits());
    }

    #[test]
    fn mono_metrics_duplicate_peak_and_scope_left() {
        let params = HelmiraParams::default();
        let mut state = DspState::new(48_000.0);
        let mut left = [0.0; 1];
        left[0] = -0.5;
        let mut outputs = [&mut left[..]];
        let mut buffer = AudioBuffer::from_slices_checked(&[], &mut outputs, 1);

        state.publish_output_metrics(&params, &mut buffer, 0, 1);

        assert_eq!(
            f32::from_bits(params.output_peak_l.load(Ordering::Relaxed)),
            0.5
        );
        assert_eq!(
            f32::from_bits(params.output_peak_r.load(Ordering::Relaxed)),
            0.5
        );
        assert_eq!(params.output_tap.drain()[0].to_bits(), (-0.5_f32).to_bits());
    }
}

#[cfg(test)]
mod ram_cap_tests {
    use super::*;

    #[test]
    fn preallocation_caps_match_locked_limits() {
        assert_eq!(STUTTER_MAX_SAMPLES, 48_000);
        assert_eq!(STUTTER_MAX_SAMPLES_F, 48_000.0);
        assert_eq!(MAX_DELAY_SAMPLES, 291_000);
        assert_eq!(MAX_DELAY_SAMPLES_F, 290_999.0);
        assert_eq!(StutterState::new().buf.len(), STUTTER_MAX_SAMPLES);
    }
}

#[cfg(test)]
mod route_fingerprint_tests {
    use super::*;

    #[test]
    fn routes_rebuild_only_when_fingerprint_changes() {
        let params = HelmiraParams::default();
        let mut state = DspState::new(48_000.0);
        let mut samples = [0.0; 1];
        let mut outputs = [&mut samples[..]];
        let mut buffer = AudioBuffer::from_slices_checked(&[], &mut outputs, 1);
        let clock = TempoContext {
            bpm: FALLBACK_BPM,
            position_beats: None,
        };

        state.render_range(&params, &mut buffer, 0, 1, clock);
        assert_eq!(state.rebuild_count, 1);
        state.render_range(&params, &mut buffer, 0, 1, clock);
        assert_eq!(state.rebuild_count, 1);

        params.set_plain(54, 1.0);
        state.render_range(&params, &mut buffer, 0, 1, clock);
        assert_eq!(state.rebuild_count, 2);
        params.set_plain(56, 0.5);
        params.set_plain(59, 0.25);
        state.render_range(&params, &mut buffer, 0, 1, clock);
        assert_eq!(state.rebuild_count, 3);
        params.set_plain(56, -0.5);
        params.set_plain(59, -0.25);
        state.render_range(&params, &mut buffer, 0, 1, clock);
        assert_eq!(state.rebuild_count, 4);
    }

    #[test]
    fn fingerprint_changes_when_two_route_amounts_flip_sign() {
        let params = HelmiraParams::default();
        params.set_plain(56, 0.5);
        params.set_plain(59, 0.25);
        let positive = routes_fingerprint(&params);

        params.set_plain(56, -0.5);
        params.set_plain(59, -0.25);

        assert_ne!(routes_fingerprint(&params), positive);
    }
}

#[cfg(test)]
mod arp_regression_tests {
    use super::*;

    fn params() -> HelmiraParams {
        let params = HelmiraParams::default();
        for (id, value) in [
            (178, 1.0),
            (180, 0.0),
            (179, 2.0),
            (182, 0.0),
            (2, 0.0),
            (3, 0.0),
            (4, 1.0),
            (5, 0.0),
            (165, 0.0),
            (171, 0.0),
        ] {
            params.set_plain(id, value);
        }
        params
    }

    fn render(
        state: &mut DspState,
        params: &HelmiraParams,
        frames: usize,
        notes: &[NoteEvent],
        midi: &[(u32, MidiMessage)],
    ) -> ProcessStatus {
        let mut left = vec![0.0; frames];
        let mut right = vec![0.0; frames];
        let mut outputs = [&mut left[..], &mut right[..]];
        let mut buffer = AudioBuffer::from_slices_checked(&[], &mut outputs, frames);
        let mut context = ProcessContext::new(48_000.0, frames);
        for &event in notes {
            context.notes.push(event);
        }
        for &(offset, message) in midi {
            context.midi.push(offset, message);
        }
        process(state, params, &mut buffer, &mut context)
    }

    #[test]
    fn arp_regression_synthetic_gate_ignores_pedal() {
        let params = params();
        let mut state = DspState::new(48_000.0);
        state.sustain_pedal = true;
        let event = ArpEvent {
            on: true,
            key: 60,
            source_key: 60,
            velocity: 1.0,
            note_id: crate::arp::ARP_NOTE_ID_BASE,
            sample_offset: 0,
        };
        apply_arp_event(&mut state, &params, event);
        apply_arp_event(&mut state, &params, ArpEvent { on: false, ..event });
        assert!(!state.voices[0].sustained);
        assert!(!state.voices[0].gated);
    }

    #[test]
    fn arp_regression_pedal_holds_input_until_pedal_up() {
        let params = params();
        let mut state = DspState::new(48_000.0);
        render(
            &mut state,
            &params,
            8,
            &[NoteEvent::on(0, 1, 60, 1.0), NoteEvent::off(1, 1, 60, 0.0)],
            &[(0, MidiMessage::control_change(0, 64, 127))],
        );
        assert_eq!(state.arp.held_count(), 1);
        render(
            &mut state,
            &params,
            8,
            &[],
            &[(0, MidiMessage::control_change(0, 64, 0))],
        );
        assert_eq!(state.arp.held_count(), 0);
    }

    #[test]
    fn arp_regression_overlapping_ids_keep_pitch_until_last_off() {
        let params = params();
        let mut state = DspState::new(48_000.0);
        render(
            &mut state,
            &params,
            8,
            &[
                NoteEvent::on(0, 1, 60, 1.0),
                NoteEvent::on(0, 2, 60, 1.0),
                NoteEvent::off(1, 1, 60, 0.0),
            ],
            &[],
        );
        assert_eq!(state.arp.held_count(), 1);
        render(
            &mut state,
            &params,
            8,
            &[NoteEvent::off(0, 2, 60, 0.0)],
            &[],
        );
        assert_eq!(state.arp.held_count(), 0);
    }

    #[test]
    fn arp_regression_wildcard_off_and_addressed_choke() {
        let params = params();
        let mut state = DspState::new(48_000.0);
        let choke = NoteEvent {
            kind: NoteEventKind::Choke,
            ..NoteEvent::off(1, 1, 60, 0.0)
        };
        render(
            &mut state,
            &params,
            8,
            &[
                NoteEvent::on(0, 1, 60, 1.0),
                NoteEvent::on(0, 2, 64, 1.0),
                choke,
            ],
            &[],
        );
        assert_eq!(state.arp.held_count(), 1);
        render(
            &mut state,
            &params,
            8,
            &[NoteEvent::off(0, -1, -1, 0.0)],
            &[],
        );
        assert_eq!(state.arp.held_count(), 0);
    }

    #[test]
    fn arp_regression_gate_gap_stays_awake() {
        let params = params();
        let mut state = DspState::new(48_000.0);
        let status = render(
            &mut state,
            &params,
            6000,
            &[NoteEvent::on(0, 1, 60, 1.0)],
            &[],
        );
        assert_eq!(state.arp.held_count(), 1);
        assert!(!state.voices.iter().any(|voice| voice.assigned));
        assert!(matches!(status, ProcessStatus::Continue));
    }

    #[test]
    fn arp_regression_large_block_matches_small_blocks() {
        let params = params();
        params.set_plain(180, 3.0);
        params.set_plain(181, 11.0);
        let mut large = DspState::new(48_000.0);
        render(
            &mut large,
            &params,
            48000,
            &[NoteEvent::on(0, 1, 60, 1.0)],
            &[],
        );
        let mut small = DspState::new(48_000.0);
        render(
            &mut small,
            &params,
            128,
            &[NoteEvent::on(0, 1, 60, 1.0)],
            &[],
        );
        for _ in 1..375 {
            render(&mut small, &params, 128, &[], &[]);
        }
        assert_eq!(small.voice_age, 48);
        assert_eq!(large.voice_age, small.voice_age);
    }

    #[test]
    fn arp_regression_generated_steps_do_not_emit_host_note_ends() {
        let params = params();
        let mut state = DspState::new(48_000.0);
        render(
            &mut state,
            &params,
            24000,
            &[NoteEvent::on(0, 1, 60, 1.0)],
            &[],
        );
        assert!(
            state.pending_ends.is_empty(),
            "synthetic step IDs do not belong to the host"
        );
    }

    #[test]
    fn arp_regression_addressed_choke_stops_only_its_source_pitch() {
        let params = params();
        params.set_plain(183, 2.0);
        let mut state = DspState::new(48_000.0);
        render(
            &mut state,
            &params,
            8,
            &[NoteEvent::on(0, 1, 60, 1.0), NoteEvent::on(0, 2, 64, 1.0)],
            &[],
        );
        assert!(
            state
                .voices
                .iter()
                .any(|voice| voice.assigned && voice.key == 60)
        );
        for (key, source_key, id) in [(72, 60, 99), (64, 64, 100)] {
            apply_arp_event(
                &mut state,
                &params,
                ArpEvent {
                    on: true,
                    key,
                    source_key,
                    note_id: crate::arp::ARP_NOTE_ID_BASE + id,
                    velocity: 1.0,
                    sample_offset: 0,
                },
            );
        }
        let choke = NoteEvent {
            kind: NoteEventKind::Choke,
            ..NoteEvent::off(0, 1, 60, 0.0)
        };
        render(&mut state, &params, 8, &[choke], &[]);
        assert_eq!(state.arp.held_count(), 1);
        assert!(
            !state
                .voices
                .iter()
                .any(|voice| voice.assigned && voice.key == 60)
        );
        assert!(
            !state
                .voices
                .iter()
                .any(|voice| voice.assigned && voice.key == 72)
        );
        assert!(
            state
                .voices
                .iter()
                .any(|voice| voice.assigned && voice.key == 64)
        );
    }

    #[test]
    fn arp_input_host_ends_follow_owner_release_with_original_address() {
        let params = params();
        let mut state = DspState::new(48000.0);
        let on = NoteEvent {
            port_index: 2,
            channel: 3,
            ..NoteEvent::on(0, 17, 60, 1.0)
        };
        render(&mut state, &params, 8, &[on], &[]);
        assert!(state.pending_ends.is_empty());
        let off = NoteEvent {
            sample_offset: 3,
            kind: NoteEventKind::Off { velocity: 0.0 },
            ..on
        };
        render(&mut state, &params, 8, &[off], &[]);
        assert_eq!(
            state.pending_ends.iter().collect::<Vec<_>>(),
            vec![NoteEvent {
                sample_offset: 3,
                note_id: 17,
                port_index: 2,
                channel: 3,
                key: 60,
                kind: NoteEventKind::End
            }]
        );
        render(&mut state, &params, 8, &[], &[]);
        assert!(state.pending_ends.is_empty());
    }

    #[test]
    fn arp_input_ends_on_pedal_latch_and_disable_edges_without_duplicates() {
        for mode in 0..3 {
            let params = params();
            if mode == 1 {
                params.set_plain(192, 1.0);
            }
            let mut state = DspState::new(48000.0);
            let pedal = [(0, MidiMessage::control_change(0, 64, 127))];
            render(
                &mut state,
                &params,
                8,
                &[NoteEvent::on(0, 7, 60, 1.0)],
                if mode == 0 { &pedal } else { &[] },
            );
            if mode < 2 {
                render(
                    &mut state,
                    &params,
                    8,
                    &[NoteEvent::off(0, 7, 60, 0.0)],
                    &[],
                );
                assert!(state.pending_ends.is_empty());
            }
            let pedal_up = [(2, MidiMessage::control_change(0, 64, 0))];
            if mode == 1 {
                params.set_plain(192, 0.0);
            }
            if mode == 2 {
                params.set_plain(178, 0.0);
            }
            render(
                &mut state,
                &params,
                8,
                &[],
                if mode == 0 { &pedal_up } else { &[] },
            );
            let ends: Vec<_> = state.pending_ends.iter().collect();
            assert_eq!(ends.len(), 1, "mode {mode}");
            assert_eq!(ends[0].note_id, 7);
            render(&mut state, &params, 8, &[], &[]);
            assert!(state.pending_ends.is_empty());
        }
    }

    #[test]
    fn arp_regression_choke_also_stops_original_tail_transferred_on_enable() {
        let params = params();
        params.set_plain(178, 0.0);
        params.set_plain(5, 2.0);
        let mut state = DspState::new(48000.0);
        render(&mut state, &params, 8, &[NoteEvent::on(0, 1, 60, 1.0)], &[]);
        params.set_plain(178, 1.0);
        render(&mut state, &params, 8, &[NoteEvent::on(0, 2, 64, 1.0)], &[]);
        let choke = NoteEvent {
            kind: NoteEventKind::Choke,
            ..NoteEvent::off(0, 1, 60, 0.0)
        };
        render(&mut state, &params, 8, &[choke], &[]);
        assert_eq!(state.arp.held_count(), 1);
        assert!(
            !state
                .voices
                .iter()
                .any(|voice| voice.assigned && voice.key == 60)
        );
    }
}

#[cfg(test)]
mod keyboard_route_tests {
    use super::*;

    #[test]
    fn filter_envelope_depth_above_64_reaches_the_filter() {
        for (base, depth) in [(28.0_f32, 100.0_f32), (127.0, -100.0)] {
            let params = HelmiraParams::default();
            for (id, value) in [
                (142, 1.0),
                (143, base),
                (36, depth),
                (32, 0.0),
                (33, 0.0),
                (34, 1.0),
            ] {
                params.set_plain(id, f64::from(value));
            }
            let mut state = DspState::new(48_000.0);
            start_note(&mut state, &params, 0, 1, 69, 1.0);
            let mut left = [0.0; 32];
            let mut outputs = [&mut left[..]];
            let mut buffer = AudioBuffer::from_slices_checked(&[], &mut outputs, 32);
            state.render_range(
                &params,
                &mut buffer,
                0,
                32,
                TempoContext {
                    bpm: FALLBACK_BPM,
                    position_beats: None,
                },
            );
            let expected = filter_cutoff_hz(base, 0.0, 69, 0.0, 1.0, depth, 0.0, 48_000.0);
            assert!(
                (state.voices[0].filter_cache.cutoff - expected).abs() < 0.01,
                "depth {depth}: {} versus {expected}",
                state.voices[0].filter_cache.cutoff
            );
        }
    }

    #[test]
    fn keyboard_routes_traverse_complete_destination_spans_both_directions() {
        // Plain destination domains; time and free LFO rate use curved domains below.
        for (destination, minimum, maximum) in [
            (2, 28.0, 127.0),
            (8, -1.0, 1.0),
            (9, -48.0, 48.0),
            (10, -48.0, 48.0),
            (11, -1.0, 1.0),
            (12, -1.0, 1.0),
            (16, -1.0, 1.0),
            (17, -128.0, 128.0),
            (42, -24.0, 24.0),
            (43, -1.0, 1.0),
            (44, -1.0, 1.0),
            (52, -1.0, 1.0),
            (56, -1.0, 1.0),
            (59, -1.0, 1.0),
            (62, -1.0, 1.0),
            (64, 0.01, 20.0),
            (70, -1.0, 1.0),
            (73, -1.0, 1.0),
            (77, 0.0, 1.0),
            (80, -1.0, 4.0),
        ] {
            for source in [9_u16, 10, 11, 12, 13] {
                for direction in [-1.0, 1.0] {
                    let params = HelmiraParams::default();
                    params.set_plain(54, f64::from(source));
                    params.set_plain(55, f64::from(destination));
                    params.set_plain(56, direction);
                    let mut routes = ModRouteTable::<64>::new();
                    rebuild_user_routes(&params, &mut routes);
                    let mut sources = [0.0; 14];
                    sources[usize::from(source)] = 1.0;
                    let delta =
                        accumulate_routes_in_range(&routes, &sources, 0, D_MAX).amount(destination);
                    let (base, expected) = if direction > 0.0 {
                        (minimum, maximum)
                    } else {
                        (maximum, minimum)
                    };
                    assert!(
                        (base + delta - expected).abs() < 1e-4,
                        "destination {destination}, source {source}, direction {direction}: {delta}"
                    );
                }
            }
        }
    }

    #[test]
    fn curved_domains_still_cover_full_control_ranges() {
        for dst in [18, 19, 21, 22, 23, 25, 26, 27, 29] {
            assert_eq!(modulated_time(0.0, route_scale(dst)), 16.0);
            assert_eq!(modulated_time(16.0, -route_scale(dst)), 0.0);
        }
        for dst in [45, 57, 60] {
            assert_eq!(modulated_rate(1.0 / 128.0, route_scale(dst)), 64.0);
            assert_eq!(modulated_rate(64.0, -route_scale(dst)), 1.0 / 128.0);
        }
    }

    #[test]
    fn route_aftertouch_to_amp_changes_level() {
        let mut routes = ModRouteTable::<64>::new();
        assert!(routes.add(ModRoute::new(10, DST_AMP, 0.5)));
        let mut src = [0.0; 14];
        src[10] = 1.0;

        let dst = accumulate_poly_routes(&routes, &src);

        assert_eq!(dst.amount(DST_AMP), 0.5);
    }

    #[test]
    fn route_pitch_wheel_source_raw_not_scaled_by_range() {
        let mut routes = ModRouteTable::<64>::new();
        assert!(routes.add(ModRoute::new(13, DST_AMP, 1.0)));
        let mut src = [0.0; 14];
        src[13] = 1.0;
        let params = HelmiraParams::default();
        params.set_plain(202, 12.0);

        let dst = accumulate_poly_routes(&routes, &src);

        assert_eq!(dst.amount(DST_AMP), 1.0);
    }

    #[test]
    fn route_note_source_scales_with_key() {
        let mut routes = ModRouteTable::<64>::new();
        assert!(routes.add(ModRoute::new(11, DST_AMP, 1.0)));
        let mut src = [0.0; 14];
        src[11] = 60.0 / 127.0;

        let dst = accumulate_poly_routes(&routes, &src);

        assert!((dst.amount(DST_AMP) - (60.0 / 127.0)).abs() < 1.0e-6);
    }

    #[test]
    fn poly_route_scales_match_locked_destination_ranges() {
        for (dst, expected) in [
            (13, 1.0),
            (14, 2.0),
            (15, 32.0),
            (17, 256.0),
            (45, 13.0),
            (48, 1.0),
            (57, 13.0),
            (60, 13.0),
            (65, 13.0),
        ] {
            assert_eq!(route_scale(dst), expected, "destination {dst}");
        }
    }
}

#[cfg(test)]
mod mono_destination_tests {
    use super::*;

    fn render_bus(params: &HelmiraParams, samples: usize) -> Vec<f32> {
        let mut state = DspState::new(48_000.0);
        start_note(&mut state, params, 0, 1, 69, 1.0);
        let mut left = vec![0.0; samples];
        let mut right = vec![0.0; samples];
        let mut outputs = [&mut left[..], &mut right[..]];
        let mut buffer = AudioBuffer::from_slices_checked(&[], &mut outputs, samples);
        let clock = TempoContext {
            bpm: FALLBACK_BPM,
            position_beats: None,
        };
        state.render_range(params, &mut buffer, 0, samples, clock);
        state.apply_bus_fx(params, &mut buffer, 0, samples, clock.bpm);
        left
    }

    fn route_params(dst: u16) -> HelmiraParams {
        let params = HelmiraParams::default();
        params.set_plain(54, f64::from(SRC_AMP_ENV));
        params.set_plain(55, f64::from(dst));
        params.set_plain(56, 1.0);
        params
    }

    #[test]
    fn distortion_drive_route_changes_bus() {
        let dry = route_params(68);
        dry.set_plain(161, 1.0);
        dry.set_plain(164, 1.0);
        dry.set_plain(56, 0.0);
        let routed = route_params(68);
        routed.set_plain(161, 1.0);
        routed.set_plain(164, 1.0);
        let dry = render_bus(&dry, 128);
        let wet = render_bus(&routed, 128);
        assert!(wet.iter().zip(dry).any(|(a, b)| (a - b).abs() > 1.0e-5));
    }

    #[test]
    fn delay_mix_route_changes_bus() {
        let dry = route_params(71);
        dry.set_plain(165, 1.0);
        dry.set_plain(167, 0.0);
        dry.set_plain(56, 0.0);
        let routed = route_params(71);
        routed.set_plain(165, 1.0);
        routed.set_plain(167, 0.0);
        let dry = render_bus(&dry, 128);
        let wet = render_bus(&routed, 128);
        assert!(wet.iter().zip(dry).any(|(a, b)| (a - b).abs() > 1.0e-5));
    }

    #[test]
    fn master_route_changes_output_level() {
        let dry = route_params(55);
        dry.set_plain(56, 0.0);
        let routed = route_params(55);
        let dry = render_bus(&dry, 64);
        let wet = render_bus(&routed, 64);
        assert!(wet.iter().zip(dry).any(|(a, b)| (a - b).abs() > 1.0e-5));
    }

    #[test]
    fn mono_routes_use_global_sources_and_newest_voice_sources_once() {
        let params = HelmiraParams::default();
        params.set_plain(54, f64::from(SRC_NOTE));
        params.set_plain(55, 55.0);
        params.set_plain(56, 0.5);
        params.set_plain(57, f64::from(SRC_MOD_WHEEL));
        params.set_plain(58, 55.0);
        params.set_plain(59, 0.5);
        let mut state = DspState::new(48_000.0);
        state.mod_wheel = 0.5;
        // Newest note occupies slot 0, while slot 1 is visited last by render.
        start_note(&mut state, &params, 1, 1, 64, 1.0);
        start_note(&mut state, &params, 0, 2, 127, 1.0);
        let mut left = [0.0; 1];
        let mut right = [0.0; 1];
        let mut outputs = [&mut left[..], &mut right[..]];
        let mut buffer = AudioBuffer::from_slices_checked(&[], &mut outputs, 1);
        state.render_range(
            &params,
            &mut buffer,
            0,
            1,
            TempoContext {
                bpm: FALLBACK_BPM,
                position_beats: None,
            },
        );
        assert_eq!(state.mono_routes.amount(55), 0.75);
    }
}
