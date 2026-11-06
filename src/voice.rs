//! One monophonic voice: AURA saw + ADSR, sample-accurate note edges.

use aura::dsp::envelope::Adsr;
use aura::dsp::oscillator::{Oscillator, Waveform};
use aura::midi::midi_note_to_freq;
use aura::prelude::*;

use crate::HelmiraParams;

const FALLBACK_SR: f32 = 44_100.0;
const FALLBACK_HZ: f32 = 440.0;

pub struct DspState {
    osc: Oscillator,
    env: Adsr,
    note_id: i32,
    key: i16,
    assigned: bool,
    pending_ends: NoteBuffer,
    inbound: NoteBuffer,
    sr: f32,
}

impl DspState {
    pub fn new(sample_rate: f64) -> Self {
        let sr = sanitize_sr(sample_rate);
        let mut pending_ends = NoteBuffer::new();
        pending_ends.reserve(8);
        let mut inbound = NoteBuffer::new();
        inbound.reserve(64);
        Self {
            osc: make_osc(sr),
            env: make_env(sr),
            note_id: -1,
            key: 0,
            assigned: false,
            pending_ends,
            inbound,
            sr,
        }
    }

    pub fn reset(&mut self, sample_rate: f64) {
        let sr = sanitize_sr(sample_rate);
        self.sr = sr;
        self.osc = make_osc(sr);
        self.env = make_env(sr);
        self.note_id = -1;
        self.key = 0;
        self.assigned = false;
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

fn make_osc(sample_rate: f32) -> Oscillator {
    Oscillator::new(Waveform::Saw, FALLBACK_HZ, sample_rate).unwrap_or_else(|_| {
        Oscillator::new(Waveform::Saw, FALLBACK_HZ, FALLBACK_SR).expect("fallback oscillator")
    })
}

fn make_env(sample_rate: f32) -> Adsr {
    Adsr::with_sample_rate(0.0, 0.0, 1.0, 0.0, sample_rate)
        .unwrap_or_else(|_| Adsr::new(0.0, 0.0, 1.0, 0.0).expect("fallback envelope"))
}

fn apply_amp(params: &HelmiraParams, env: &mut Adsr) {
    env.attack_time = params.amp_attack.value().max(0.0);
    env.decay_time = params.amp_decay.value().max(0.0);
    env.sustain_level = params.amp_sustain.value().clamp(0.0, 1.0);
    env.release_time = params.amp_release.value().max(0.0);
}

fn start_note(state: &mut DspState, params: &HelmiraParams, note_id: i32, key: i16) {
    let key_u8 = u8::try_from(key.clamp(0, 127)).unwrap_or(69);
    let hz = midi_note_to_freq(key_u8);
    let _ = state.osc.set_frequency(hz);
    state.osc.reset_phase();
    apply_amp(params, &mut state.env);
    state.env.gate_on();
    state.note_id = note_id;
    state.key = key;
    state.assigned = true;
}

fn midi_to_notes(midi: &MidiBuffer, dest: &mut NoteBuffer) {
    for ev in midi.iter() {
        let msg = ev.message;
        if matches!(msg.status, aura::MidiStatus::ControlChange) && matches!(msg.data1, 120 | 123) {
            dest.push(NoteEvent {
                sample_offset: ev.sample_offset,
                note_id: -1,
                port_index: -1,
                channel: -1,
                key: -1,
                kind: NoteEventKind::Choke,
            });
            continue;
        }
        let Some(note) = msg.note_number() else {
            continue;
        };
        let key = i16::from(note);
        let note_id = i32::from(note);
        if msg.is_note_on() {
            dest.push(NoteEvent::on(
                ev.sample_offset,
                note_id,
                key,
                f64::from(msg.data2) / 127.0,
            ));
        } else if msg.is_note_off() {
            dest.push(NoteEvent::off(ev.sample_offset, note_id, key, 0.0));
        }
    }
}

fn apply_event(state: &mut DspState, params: &HelmiraParams, ev: NoteEvent) {
    match ev.kind {
        NoteEventKind::On { .. } => start_note(state, params, ev.note_id, ev.key),
        NoteEventKind::Off { .. } => {
            if state.assigned && ev.matches_voice(state.note_id, state.key) {
                apply_amp(params, &mut state.env);
                state.env.gate_off();
            }
        }
        NoteEventKind::Choke => {
            if state.assigned && ev.matches_voice(state.note_id, state.key) {
                state.env = make_env(state.sr);
            }
        }
        NoteEventKind::End
        | NoteEventKind::Expression { .. }
        | NoteEventKind::ParamMod { .. }
        | NoteEventKind::ParamValue { .. } => {}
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
        apply_amp(params, &mut self.env);
        let master = params.master.value();
        let outs = buffer.num_outputs();
        for sample_index in from..to {
            let sample = self.osc.next_sample() * self.env.next_value() * master;
            for channel in 0..outs {
                buffer.output(channel)[sample_index] = sample;
            }
            if self.assigned && !self.env.is_active() {
                #[allow(clippy::cast_possible_truncation)]
                self.pending_ends
                    .push(NoteEvent::end(sample_index as u32, self.note_id, self.key));
                self.assigned = false;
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
        midi_to_notes(&context.midi, &mut state.inbound);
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
