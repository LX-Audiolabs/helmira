use super::*;

fn block(
    state: &mut DspState,
    params: &HelmiraParams,
    notes: NoteBuffer,
    midi: MidiBuffer,
    bpm: f64,
) {
    let mut left = [0.0; 512];
    let mut right = [0.0; 512];
    let mut outputs = [&mut left[..], &mut right[..]];
    let mut buffer = AudioBuffer::from_slices_checked(&[], &mut outputs, 512);
    let mut context = ProcessContext::new(48_000.0, 512)
        .with_notes(notes)
        .with_midi(midi)
        .with_transport(aura::Transport {
            playing: false,
            tempo: Some(bpm),
            position_beats: Some(0.0),
            ..Default::default()
        });
    process(state, params, &mut buffer, &mut context);
}

#[test]
fn stopped_transport_step_preview_advances_at_host_bpm() {
    for (bpm, expected) in [(120.0, 2), (240.0, 5)] {
        let params = HelmiraParams::default();
        params.set_plain(104, 8.0);
        params.set_plain(106, 1.0);
        params.set_plain(107, 9.0);
        params.set_plain(108, 2.0);
        let mut state = DspState::new(48_000.0);
        for _ in 0..32 {
            block(
                &mut state,
                &params,
                NoteBuffer::new(),
                MidiBuffer::new(),
                bpm,
            );
        }
        assert_eq!(state.step_index, expected, "host BPM {bpm}");
    }
}

#[test]
fn stopped_transport_arp_uses_host_bpm_and_releases_last_key() {
    let mut counts = Vec::new();
    for bpm in [120.0, 240.0] {
        let params = HelmiraParams::default();
        params.set_plain(178, 1.0);
        params.set_plain(180, 1.0);
        params.set_plain(181, 9.0);
        params.set_plain(5, 0.01);
        let mut state = DspState::new(48_000.0);
        let mut notes = NoteBuffer::new();
        notes.push(NoteEvent::on(0, 60, 60, 1.0));
        block(&mut state, &params, notes, MidiBuffer::new(), bpm);
        let mut highest_note_id = state.arp_active_note_id;
        for _ in 1..32 {
            block(
                &mut state,
                &params,
                NoteBuffer::new(),
                MidiBuffer::new(),
                bpm,
            );
            highest_note_id = highest_note_id.max(state.arp_active_note_id);
        }
        assert!(highest_note_id >= crate::arp::ARP_NOTE_ID_BASE);
        counts.push(highest_note_id);
        let mut notes = NoteBuffer::new();
        notes.push(NoteEvent::off(127, 60, 60, 0.0));
        block(&mut state, &params, notes, MidiBuffer::new(), bpm);
        for _ in 0..4 {
            block(
                &mut state,
                &params,
                NoteBuffer::new(),
                MidiBuffer::new(),
                bpm,
            );
        }
        assert_eq!(state.arp.held_count(), 0);
        assert!(!state.voices.iter().any(|v| v.assigned));
    }
    assert!(
        counts[1] > counts[0],
        "higher BPM must generate more notes: {counts:?}"
    );
}

#[test]
fn midi_note_off_is_not_lost_in_expression_only_native_buffer() {
    for arp in [0.0, 1.0] {
        let params = HelmiraParams::default();
        params.set_plain(178, arp);
        params.set_plain(5, 0.01);
        params.set_plain(4, 0.9);
        params.set_plain(104, 7.0);
        params.set_plain(106, 1.0);
        params.set_plain(107, 9.0);
        params.set_plain(108, 2.0);
        params.set_plain(191, 2.0);
        let mut state = DspState::new(48_000.0);
        let mut midi = MidiBuffer::new();
        midi.push(0, MidiMessage::note_on(0, 60, 100));
        block(&mut state, &params, NoteBuffer::new(), midi, 138.0);
        let mut midi = MidiBuffer::new();
        midi.push(100, MidiMessage::note_off(0, 60, 0));
        let mut notes = NoteBuffer::new();
        notes.push(NoteEvent {
            kind: NoteEventKind::Expression {
                id: NoteExpression::Pressure,
                value: 0.5,
            },
            ..NoteEvent::on(0, 60, 60, 1.0)
        });
        block(&mut state, &params, notes, midi, 138.0);
        for _ in 0..4 {
            block(
                &mut state,
                &params,
                NoteBuffer::new(),
                MidiBuffer::new(),
                138.0,
            );
        }
        assert!(
            !state.voices.iter().any(|v| v.assigned),
            "stuck voice, arp={arp}"
        );
    }
}
