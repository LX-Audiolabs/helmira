//! 32-voice polyphonic pool: four AURA oscillators + ADSR.

use aura::dsp::envelope::Adsr;
use aura::dsp::oscillator::{Oscillator, Waveform};
use aura::midi::midi_note_to_freq;
use aura::prelude::*;

use crate::HelmiraParams;

const MAX_VOICES: usize = 32;
const FEEDBACK_DELAY_LEN: usize = 8192;
const MAX_FEEDBACK_SAMPLES: f32 = 8000.0;
const FALLBACK_SR: f32 = 44_100.0;
const FALLBACK_HZ: f32 = 440.0;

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
    xmod1: f32,
    xmod2: f32,
    feedback: FeedbackDelay,
    sub: Oscillator,
    noise: Oscillator,
    env: Adsr,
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
            xmod1: 0.0,
            xmod2: 0.0,
            feedback: FeedbackDelay::new(),
            sub: make_osc(sample_rate),
            noise: make_noise(sample_rate),
            env: make_env(sample_rate),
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
    // shortcut: AURA PolyBLEP and triangle integrator see the lookup jump; upgrade when lookup-without-advance exists.
    let p = osc.phase();
    let dt = osc.phase_increment();
    let off = if offset.is_finite() { offset } else { 0.0 };
    osc.set_phase(p + off);
    let sample = osc.next_sample();
    osc.set_phase(p + dt);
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

fn apply_amp(params: &HelmiraParams, env: &mut Adsr) {
    env.attack_time = params.amp_attack.value().max(0.0);
    env.decay_time = params.amp_decay.value().max(0.0);
    env.sustain_level = params.amp_sustain.value().clamp(0.0, 1.0);
    env.release_time = params.amp_release.value().max(0.0);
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

fn apply_voice_wave(voice: &mut Voice, params: &HelmiraParams, sr: f32) {
    apply_osc_wave(&mut voice.osc1, sr, params.osc_1_waveform.value());
    apply_osc_wave(&mut voice.osc2, sr, params.osc_2_waveform.value());
    apply_osc_wave(&mut voice.sub, sr, params.sub_waveform.value());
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
    voice.xmod1 = 0.0;
    voice.xmod2 = 0.0;
    voice.feedback.clear();
    voice.sub.reset_phase();
    voice.noise.reset_phase();
    apply_amp(params, &mut voice.env);
    voice.env.gate_on();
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
                    voice.gated = false;
                }
            }
        }
        NoteEventKind::Choke => {
            for voice in &mut state.voices {
                if voice.assigned && ev.matches_voice(voice.note_id, voice.key) {
                    voice.env = make_env(state.sr);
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
            voice.xmod1 = 0.0;
            voice.xmod2 = 0.0;
            voice.feedback.clear();
            voice.sub = make_osc(sr);
            voice.noise = make_noise(sr);
            voice.env = make_env(sr);
            voice.note_id = -1;
            voice.key = 0;
            voice.assigned = false;
            voice.gated = false;
            voice.reset_expressions();
        }
        self.pending_ends.clear();
        self.inbound.clear();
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
            let gain1 = osc_gain(params.osc_1_volume.value());
            let gain2 = osc_gain(params.osc_2_volume.value());
            let gain_sub = osc_gain(params.sub_volume.value());
            let gain_noise = osc_gain(params.noise_volume.value());
            let feedback_amount = params.osc_feedback_amount.value();
            let feedback_period = feedback_period(
                sr,
                voice.key,
                voice.tuning,
                params.osc_feedback_transpose.value(),
                params.osc_feedback_tune.value(),
            );
            for sample_index in from..to {
                let x1 = voice.xmod1;
                let x2 = voice.xmod2;
                let amount = params.cross_modulation.value();
                let (s1, s2) = if !amount.is_finite() || amount <= 0.0 {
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
                let mix = s1 * gain1
                    + s2 * gain2
                    + voice.sub.next_sample() * gain_sub
                    + voice.noise.next_sample() * gain_noise;
                let mix = voice.feedback.tick(mix, feedback_period, feedback_amount);
                let mono = mix
                    * voice.env.next_value()
                    * master
                    * voice.volume.clamp(0.0, 4.0)
                    * voice.pressure.clamp(0.0, 1.0);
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
