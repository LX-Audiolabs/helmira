//! 32-voice polyphonic pool: AURA oscillators, Helm-style unison, feedback, and ADSR.

use aura::dsp::envelope::Adsr;
use aura::dsp::mod_route_table::ModRouteTable;
use aura::dsp::modulation::{Lfo, LfoShape};
use aura::dsp::oscillator::{Oscillator, Waveform};
use aura::midi::midi_note_to_freq;
use aura::prelude::*;

use crate::HelmiraParams;

const MAX_VOICES: usize = 32;
const MAX_UNISON: usize = 15;
const FEEDBACK_DELAY_LEN: usize = 8192;
const MAX_FEEDBACK_SAMPLES: f32 = 8000.0;
const FALLBACK_SR: f32 = 44_100.0;
const FALLBACK_HZ: f32 = 440.0;

const SRC_AMP_ENV: u16 = 0;
const SRC_MOD_ENV: u16 = 1;
const SRC_FIL_ENV: u16 = 2;
const SRC_POLY_LFO: u16 = 3;
const DST_PITCH: u16 = 0;
const DST_AMP: u16 = 1;
#[allow(dead_code)]
const DST_FIL_CUTOFF: u16 = 2;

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

struct Voice {
    osc1: Oscillator,
    osc2: Oscillator,
    osc1_extra: [Oscillator; MAX_UNISON - 1],
    osc2_extra: [Oscillator; MAX_UNISON - 1],
    xmod1: f32,
    xmod2: f32,
    feedback: FeedbackDelay,
    sub: Oscillator,
    noise: Oscillator,
    env: Adsr,
    mod_env: Adsr,
    fil_env: Adsr,
    poly_lfo: Lfo,
    note_id: i32,
    key: i16,
    assigned: bool,
    gated: bool,
    volume: f32,
    pan: f32,
    tuning: f32,
    pressure: f32,
}

impl Voice {
    fn new(sample_rate: f32) -> Self {
        Self {
            osc1: make_osc(sample_rate),
            osc2: make_osc(sample_rate),
            osc1_extra: std::array::from_fn(|_| make_osc(sample_rate)),
            osc2_extra: std::array::from_fn(|_| make_osc(sample_rate)),
            xmod1: 0.0,
            xmod2: 0.0,
            feedback: FeedbackDelay::new(),
            sub: make_osc(sample_rate),
            noise: make_noise(sample_rate),
            env: make_env(sample_rate),
            mod_env: make_env(sample_rate),
            fil_env: make_env(sample_rate),
            poly_lfo: make_poly_lfo(sample_rate),
            note_id: -1,
            key: 0,
            assigned: false,
            gated: false,
            volume: 1.0,
            pan: 0.0,
            tuning: 0.0,
            pressure: 1.0,
        }
    }

    fn reset_expressions(&mut self) {
        self.volume = 1.0;
        self.pan = 0.0;
        self.tuning = 0.0;
        self.pressure = 1.0;
    }
}

fn make_osc(sample_rate: f32) -> Oscillator {
    Oscillator::from_host(Waveform::Saw, FALLBACK_HZ, sample_rate)
}

fn make_noise(sample_rate: f32) -> Oscillator {
    // shortcut: AURA fixes WhiteNoise seed at 42, so voices correlate; upgrade when from_host accepts a seed.
    Oscillator::from_host(Waveform::WhiteNoise, FALLBACK_HZ, sample_rate)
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
        // shortcut: Helm white-noise (11) and smooth-random (12) both use S&H until 3e wires SmoothRandom.
        11 | 12 => LfoShape::SampleAndHold,
        // shortcut: Helm step/pyramid waves 5–10 stay Sine until product-local LFO waves exist.
        _ => LfoShape::Sine,
    }
}

fn apply_poly_lfo(params: &HelmiraParams, lfo: &mut Lfo) {
    lfo.set_shape(poly_lfo_shape(params.poly_lfo_waveform.value()));
    let raw_frequency = params.poly_lfo_frequency.value();
    let frequency = if raw_frequency.is_finite() {
        raw_frequency.clamp(0.01, 20.0)
    } else {
        1.0
    };
    let _ = lfo.set_frequency(frequency);
    lfo.depth = 1.0;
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

/// Allocate a slot: same note_id retriggers, then first free, then first ungated, then slot 0.
fn alloc_slot(state: &mut DspState, ev: &NoteEvent) -> usize {
    if ev.note_id >= 0 {
        for (idx, voice) in state.voices.iter().enumerate() {
            if voice.assigned && voice.note_id == ev.note_id {
                return idx;
            }
        }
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

fn helm_waveform(raw: f32) -> Waveform {
    if !raw.is_finite() {
        return Waveform::Saw;
    }
    match raw.round() as i32 {
        0 => Waveform::Sine,
        1 => Waveform::Triangle,
        2 => Waveform::Square,
        3 => Waveform::Pulse,
        4 => Waveform::Saw,
        // shortcut: digital Helm waves 5–10 use Saw until AURA has a factory wavetable bank.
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
}

fn apply_osc_hz(osc: &mut Oscillator, key: i16, expr_tuning: f32, transpose: f32, tune: f32) {
    let key_u8 = u8::try_from(key.clamp(0, 127)).unwrap_or(69);
    let hz = midi_note_to_freq(key_u8) * 2f32.powf((expr_tuning + transpose.round() + tune) / 12.0);
    let _ = osc.set_frequency(hz);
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
    // shortcut: Helm sub_shuffle unused until a PWM/phase-warp primitive exists.
    let octave = params.sub_octave.value();
    let extra = if octave.is_finite() && octave.round() >= 1.0 {
        -12.0
    } else {
        0.0
    };
    apply_osc_hz(&mut voice.sub, voice.key, voice.tuning, -24.0 + extra, 0.0);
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

fn apply_voice_wave(voice: &mut Voice, params: &HelmiraParams, sr: f32) {
    apply_osc_wave(&mut voice.osc1, sr, params.osc_1_waveform.value());
    apply_osc_wave(&mut voice.osc2, sr, params.osc_2_waveform.value());
    apply_osc_wave(&mut voice.sub, sr, params.sub_waveform.value());
}

fn apply_unison_extras(
    extras: &mut [Oscillator; MAX_UNISON - 1],
    base: &Oscillator,
    sample_rate: f32,
    waveform: f32,
    voices: usize,
    detune_cents: f32,
    harmonize: bool,
) -> [bool; MAX_UNISON - 1] {
    // shortcut: AURA UnisonOscillator caps at 8 and uses 1/N without Helm harmonize or Cross-Mod; upgrade only if those semantics land.
    let mut audible = [false; MAX_UNISON - 1];
    for (index, osc) in extras.iter_mut().take(voices.saturating_sub(1)).enumerate() {
        let v = index + 1;
        apply_osc_wave(osc, sample_rate, waveform);
        audible[index] = osc
            .set_frequency(base.frequency() * unison_ratio(v, voices, detune_cents, harmonize))
            .is_ok();
    }
    audible
}

fn start_note(state: &mut DspState, params: &HelmiraParams, slot: usize, note_id: i32, key: i16) {
    let voice = &mut state.voices[slot];
    voice.reset_expressions();
    voice.note_id = note_id;
    voice.key = key;
    voice.assigned = true;
    voice.gated = true;
    apply_voice_wave(voice, params, state.sr);
    apply_voice_hz(voice, params);
    voice.osc1.reset_phase();
    voice.osc2.reset_phase();
    // shortcut: Helm randomizes extra phases; phase 0 is deterministic, upgrade if unison sounds too coherent.
    for osc in voice.osc1_extra.iter_mut().chain(&mut voice.osc2_extra) {
        osc.reset_phase();
    }
    voice.xmod1 = 0.0;
    voice.xmod2 = 0.0;
    voice.feedback.clear();
    voice.sub.reset_phase();
    voice.noise.reset_phase();
    apply_amp(params, &mut voice.env);
    voice.env.gate_on();
    apply_mod_env(params, &mut voice.mod_env);
    voice.mod_env.gate_on();
    apply_fil_env(params, &mut voice.fil_env);
    voice.fil_env.gate_on();
    apply_poly_lfo(params, &mut voice.poly_lfo);
    voice.poly_lfo.reset_phase();
}

fn apply_event(state: &mut DspState, params: &HelmiraParams, ev: NoteEvent) {
    match ev.kind {
        NoteEventKind::On { .. } => {
            let slot = alloc_slot(state, &ev);
            let old = &state.voices[slot];
            if old.assigned && old.note_id != ev.note_id {
                state
                    .pending_ends
                    .push(NoteEvent::end(ev.sample_offset, old.note_id, old.key));
            }
            start_note(state, params, slot, ev.note_id, ev.key);
        }
        NoteEventKind::Off { .. } => {
            for voice in &mut state.voices {
                if voice.assigned && ev.matches_voice(voice.note_id, voice.key) {
                    apply_amp(params, &mut voice.env);
                    voice.env.gate_off();
                    apply_mod_env(params, &mut voice.mod_env);
                    voice.mod_env.gate_off();
                    apply_fil_env(params, &mut voice.fil_env);
                    voice.fil_env.gate_off();
                    voice.gated = false;
                }
            }
        }
        NoteEventKind::Choke => {
            for voice in &mut state.voices {
                if voice.assigned && ev.matches_voice(voice.note_id, voice.key) {
                    voice.env = make_env(state.sr);
                    voice.mod_env = make_env(state.sr);
                    voice.fil_env = make_env(state.sr);
                    voice.poly_lfo = make_poly_lfo(state.sr);
                    voice.assigned = false;
                    voice.gated = false;
                    state.pending_ends.push(NoteEvent::end(
                        ev.sample_offset,
                        voice.note_id,
                        voice.key,
                    ));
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
                        NoteExpression::Vibrato
                        | NoteExpression::Expression
                        | NoteExpression::Brightness
                        | NoteExpression::Other(_) => {}
                    }
                }
            }
        }
        NoteEventKind::ParamMod { .. } | NoteEventKind::ParamValue { .. } => {}
    }
}

pub struct DspState {
    voices: [Voice; MAX_VOICES],
    // shortcut: routes stay empty in 3a; populate and evaluate them in later modulation slices.
    mod_routes: ModRouteTable<64>,
    pending_ends: NoteBuffer,
    inbound: NoteBuffer,
    sr: f32,
}

impl DspState {
    pub fn new(sample_rate: f64) -> Self {
        let sr = sanitize_sr(sample_rate);
        let mut pending_ends = NoteBuffer::new();
        pending_ends.reserve(MAX_VOICES);
        let mut inbound = NoteBuffer::new();
        inbound.reserve(64);
        let voices = std::array::from_fn(|_| Voice::new(sr));
        Self {
            voices,
            mod_routes: ModRouteTable::new(),
            pending_ends,
            inbound,
            sr,
        }
    }

    pub fn reset(&mut self, sample_rate: f64) {
        let sr = sanitize_sr(sample_rate);
        self.sr = sr;
        for voice in &mut self.voices {
            voice.osc1 = make_osc(sr);
            voice.osc2 = make_osc(sr);
            voice.osc1_extra = std::array::from_fn(|_| make_osc(sr));
            voice.osc2_extra = std::array::from_fn(|_| make_osc(sr));
            voice.xmod1 = 0.0;
            voice.xmod2 = 0.0;
            voice.feedback.clear();
            voice.sub = make_osc(sr);
            voice.noise = make_noise(sr);
            voice.env = make_env(sr);
            voice.mod_env = make_env(sr);
            voice.fil_env = make_env(sr);
            voice.poly_lfo = make_poly_lfo(sr);
            voice.note_id = -1;
            voice.key = 0;
            voice.assigned = false;
            voice.gated = false;
            voice.reset_expressions();
        }
        self.pending_ends.clear();
        self.inbound.clear();
        self.mod_routes.clear();
    }
}

fn sanitize_sr(sample_rate: f64) -> f32 {
    #[allow(clippy::cast_possible_truncation)]
    let sr = sample_rate as f32;
    if sr.is_finite() && sr > 0.0 {
        sr
    } else {
        FALLBACK_SR
    }
}

impl DspState {
    fn render_range(
        &mut self,
        params: &HelmiraParams,
        buffer: &mut AudioBuffer<'_, f32>,
        from: usize,
        to: usize,
    ) {
        let master = params.master.value();
        let outs = buffer.num_outputs();

        for channel in 0..outs {
            for sample_index in from..to {
                buffer.output(channel)[sample_index] = 0.0;
            }
        }

        let sr = self.sr;
        for voice in &mut self.voices {
            if !voice.assigned {
                continue;
            }
            apply_voice_wave(voice, params, sr);
            apply_voice_hz(voice, params);
            apply_amp(params, &mut voice.env);
            apply_mod_env(params, &mut voice.mod_env);
            apply_fil_env(params, &mut voice.fil_env);
            let gain1 = osc_gain(params.osc_1_volume.value());
            let gain2 = osc_gain(params.osc_2_volume.value());
            let gain_sub = osc_gain(params.sub_volume.value());
            let gain_noise = osc_gain(params.noise_volume.value());
            let unison_voices1 = unison_voice_count(params.osc_1_unison_voices.value());
            let unison_voices2 = unison_voice_count(params.osc_2_unison_voices.value());
            let detune1 = unison_detune_cents(params.osc_1_unison_detune.value());
            let detune2 = unison_detune_cents(params.osc_2_unison_detune.value());
            let harmonize1 = unison_harmonize(params.unison_1_harmonize.value());
            let harmonize2 = unison_harmonize(params.unison_2_harmonize.value());
            let audible1 = apply_unison_extras(
                &mut voice.osc1_extra,
                &voice.osc1,
                sr,
                params.osc_1_waveform.value(),
                unison_voices1,
                detune1,
                harmonize1,
            );
            let audible2 = apply_unison_extras(
                &mut voice.osc2_extra,
                &voice.osc2,
                sr,
                params.osc_2_waveform.value(),
                unison_voices2,
                detune2,
                harmonize2,
            );
            let base_hz1 = voice.osc1.frequency();
            let base_hz2 = voice.osc2.frequency();
            let base_hz_sub = voice.sub.frequency();
            let base_hz1_extra: [f32; MAX_UNISON - 1] =
                std::array::from_fn(|i| voice.osc1_extra[i].frequency());
            let base_hz2_extra: [f32; MAX_UNISON - 1] =
                std::array::from_fn(|i| voice.osc2_extra[i].frequency());
            let unison_scale1 = unison_scale(unison_voices1);
            let unison_scale2 = unison_scale(unison_voices2);
            let feedback_amount = params.osc_feedback_amount.value();
            let feedback_period = feedback_period(
                sr,
                voice.key,
                voice.tuning,
                params.osc_feedback_transpose.value(),
                params.osc_feedback_tune.value(),
            );
            for sample_index in from..to {
                apply_poly_lfo(params, &mut voice.poly_lfo);
                let lfo_value =
                    voice.poly_lfo.next_value() * finite_lfo_amp(params.poly_lfo_amplitude.value());
                let mut src = [0.0_f32; 4];
                let mut dst = [0.0_f32; 3];
                src[usize::from(SRC_AMP_ENV)] = voice.env.next_value();
                src[usize::from(SRC_MOD_ENV)] = voice.mod_env.next_value();
                src[usize::from(SRC_FIL_ENV)] = voice.fil_env.next_value();
                src[usize::from(SRC_POLY_LFO)] = lfo_value;
                self.mod_routes.accumulate(&src, &mut dst);

                // shortcut: ModRoute depth is clamped ±1, so one pitch route is ±1 st at full LFO; stack routes or add dest scale if Helm presets need deeper vibrato.
                let pitch = finite_mod(dst[usize::from(DST_PITCH)]);
                let hz_mul = 2.0_f32.powf(pitch / 12.0);
                let _ = voice.osc1.set_frequency(base_hz1 * hz_mul);
                let _ = voice.osc2.set_frequency(base_hz2 * hz_mul);
                let _ = voice.sub.set_frequency(base_hz_sub * hz_mul);
                for (osc, base_hz) in voice.osc1_extra.iter_mut().zip(base_hz1_extra) {
                    let _ = osc.set_frequency(base_hz * hz_mul);
                }
                for (osc, base_hz) in voice.osc2_extra.iter_mut().zip(base_hz2_extra) {
                    let _ = osc.set_frequency(base_hz * hz_mul);
                }

                let x1 = voice.xmod1;
                let x2 = voice.xmod2;
                let amount = params.cross_modulation.value();
                let mod_active = amount.is_finite() && amount > 0.0;
                let (mut s1, mut s2) = if !mod_active {
                    voice.xmod1 = 0.0;
                    voice.xmod2 = 0.0;
                    (voice.osc1.next_sample(), voice.osc2.next_sample())
                } else {
                    let p1 = voice.osc1.phase();
                    let p2 = voice.osc2.phase();
                    let s1 = cross_sample(&mut voice.osc1, x2);
                    let s2 = cross_sample(&mut voice.osc2, x1);
                    let amount = amount.clamp(0.0, 0.5);
                    voice.xmod1 = next_xmod(p1 + x2, amount);
                    voice.xmod2 = next_xmod(p2 + x1, amount);
                    (s1, s2)
                };
                for (osc, &audible) in voice
                    .osc1_extra
                    .iter_mut()
                    .zip(&audible1)
                    .take(unison_voices1.saturating_sub(1))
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
                        s1 += sample;
                    }
                }
                for (osc, &audible) in voice
                    .osc2_extra
                    .iter_mut()
                    .zip(&audible2)
                    .take(unison_voices2.saturating_sub(1))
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
                        s2 += sample;
                    }
                }
                s1 *= unison_scale1;
                s2 *= unison_scale2;
                let mix = s1 * gain1
                    + s2 * gain2
                    + voice.sub.next_sample() * gain_sub
                    + voice.noise.next_sample() * gain_noise;
                let mix = voice.feedback.tick(mix, feedback_period, feedback_amount);
                let mono = mix
                    * src[usize::from(SRC_AMP_ENV)]
                    * master
                    * voice.volume.clamp(0.0, 4.0)
                    * voice.pressure.clamp(0.0, 1.0)
                    * (1.0 + finite_mod(dst[usize::from(DST_AMP)])).max(0.0);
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
                    buffer.output(0)[sample_index] += mono * left_g;
                    buffer.output(1)[sample_index] += mono * right_g;
                } else {
                    buffer.output(0)[sample_index] += mono;
                }
                if !voice.env.is_active() {
                    #[allow(clippy::cast_possible_truncation)]
                    self.pending_ends.push(NoteEvent::end(
                        sample_index as u32,
                        voice.note_id,
                        voice.key,
                    ));
                    voice.assigned = false;
                    voice.gated = false;
                    break;
                }
            }
        }
    }
}

pub fn process(
    state: &mut DspState,
    params: &HelmiraParams,
    buffer: &mut AudioBuffer<'_, f32>,
    context: &mut ProcessContext,
) -> ProcessStatus {
    let n = buffer.num_samples();
    let mut t0 = 0usize;
    state.pending_ends.clear();
    if context.notes.is_empty() {
        state.inbound.clear();
        append_midi_as_notes(&mut state.inbound, &context.midi);
        let incoming = std::mem::take(&mut state.inbound);
        t0 = apply_notes(state, params, buffer, incoming.iter(), t0, n);
        state.inbound = incoming;
    } else {
        t0 = apply_notes(state, params, buffer, context.notes.iter(), t0, n);
    }
    if t0 < n {
        state.render_range(params, buffer, t0, n);
    }
    for ev in state.pending_ends.iter() {
        context.notes_out.push(ev);
    }
    ProcessStatus::Continue
}

fn apply_notes(
    state: &mut DspState,
    params: &HelmiraParams,
    buffer: &mut AudioBuffer<'_, f32>,
    events: impl Iterator<Item = NoteEvent>,
    mut t0: usize,
    n: usize,
) -> usize {
    for ev in events {
        let offset = (ev.sample_offset as usize).min(n);
        if offset > t0 {
            state.render_range(params, buffer, t0, offset);
            t0 = offset;
        }
        apply_event(state, params, ev);
    }
    t0
}

#[cfg(test)]
mod envelope_tests {
    use super::*;
    use aura::dsp::envelope::EnvelopeState;

    #[test]
    fn mod_route_table_starts_empty_and_reset_clears_routes() {
        let mut state = DspState::new(48_000.0);
        assert!(state.mod_routes.is_empty());
        assert!(
            state
                .mod_routes
                .add(aura::dsp::mod_route_table::ModRoute::new(
                    SRC_MOD_ENV,
                    DST_FIL_CUTOFF,
                    0.5,
                ))
        );

        state.reset(48_000.0);

        assert!(state.mod_routes.is_empty());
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
        start_note(&mut state, &params, 0, 1, 69);
        let mut left = [0.0; 1];
        let mut right = [0.0; 1];
        let mut outputs = [&mut left[..], &mut right[..]];
        let mut buffer = AudioBuffer::from_slices_checked(&[], &mut outputs, 1);
        state.render_range(&params, &mut buffer, 0, 1);

        assert_eq!(state.voices[0].mod_env.state(), EnvelopeState::Decay);
        assert_eq!(state.voices[0].fil_env.state(), EnvelopeState::Decay);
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
        start_note(&mut state, &params, 0, 1, 69);
        assert_eq!(state.voices[0].poly_lfo.phase(), 0.0);

        let mut left = [0.0; 64];
        let mut right = [0.0; 64];
        let mut outputs = [&mut left[..], &mut right[..]];
        let mut buffer = AudioBuffer::from_slices_checked(&[], &mut outputs, 64);
        state.render_range(&params, &mut buffer, 0, 64);
        assert!(state.voices[0].poly_lfo.phase() > 0.0);

        start_note(&mut state, &params, 0, 2, 69);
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
        let mut state = DspState::new(48_000.0);
        if route {
            assert!(
                state
                    .mod_routes
                    .add(aura::dsp::mod_route_table::ModRoute::new(
                        SRC_POLY_LFO,
                        DST_AMP,
                        1.0,
                    ))
            );
        }
        start_note(&mut state, &params, 0, 1, 69);
        let mut left = [0.0; 128];
        let mut right = [0.0; 128];
        let mut outputs = [&mut left[..], &mut right[..]];
        let mut buffer = AudioBuffer::from_slices_checked(&[], &mut outputs, 128);
        state.render_range(&params, &mut buffer, 0, 128);
        left.to_vec()
    }

    #[test]
    fn poly_lfo_empty_routes_match_baseline_mix() {
        let baseline = render_poly_lfo_params(1.0, 1.0, 0.0, false);
        let changed = render_poly_lfo_params(0.0, 20.0, 2.0, false);
        assert!(
            baseline
                .iter()
                .zip(changed)
                .all(|(a, b)| (a - b).abs() < 1e-6)
        );
    }

    #[test]
    fn poly_lfo_amp_route_changes_level() {
        let dry = render_poly_lfo_params(1.0, 1.0, 2.0, false);
        let routed = render_poly_lfo_params(1.0, 1.0, 2.0, true);
        assert!(dry.iter().any(|sample| sample.abs() > 1e-6));
        assert!(routed.iter().zip(dry).any(|(a, b)| (a - b).abs() > 1e-6));
        assert!(routed.iter().all(|sample| sample.is_finite()));
    }

    #[test]
    fn poly_lfo_pitch_route_shifts_hz() {
        // ModRoute::new clamps depth to [-1, 1]. Square LFO at phase 0 → +1.
        // depth 1 * src +1 → +1 semitone on DST_PITCH.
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
        start_note(&mut dry, &params, 0, 1, 69);
        let base_hz = dry.voices[0].osc1.frequency();

        let mut routed = DspState::new(48_000.0);
        assert!(
            routed
                .mod_routes
                .add(aura::dsp::mod_route_table::ModRoute::new(
                    SRC_POLY_LFO,
                    DST_PITCH,
                    1.0,
                ))
        );
        start_note(&mut routed, &params, 0, 1, 69);

        let mut left = [0.0; 1];
        let mut right = [0.0; 1];
        let mut outputs = [&mut left[..], &mut right[..]];
        let mut buffer = AudioBuffer::from_slices_checked(&[], &mut outputs, 1);
        routed.render_range(&params, &mut buffer, 0, 1);

        let expected = base_hz * 2.0_f32.powf(1.0 / 12.0);
        assert!(
            (routed.voices[0].osc1.frequency() - expected).abs() < 1e-3,
            "got {} want ~{expected}",
            routed.voices[0].osc1.frequency()
        );
    }
}

#[cfg(test)]
mod unison_formula_tests {
    use super::{unison_ratio, unison_scale, unison_voice_count};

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
