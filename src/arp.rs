pub const ARP_NOTE_ID_BASE: i32 = 1_000_000;
pub const ARP_MAX_HELD: usize = 32;
const ARP_OUT_CAPACITY: usize = 64;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ArpPattern {
    Up,
    Down,
    UpDown,
    AsPlayed,
    Random,
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct ArpEvent {
    pub sample_offset: u32,
    pub on: bool,
    pub key: i16,
    pub source_key: i16,
    pub velocity: f32,
    pub note_id: i32,
}

#[derive(Clone, Debug)]
pub struct ArpOutBuf {
    events: [ArpEvent; ARP_OUT_CAPACITY],
    len: usize,
}

impl Default for ArpOutBuf {
    fn default() -> Self {
        Self {
            events: [ArpEvent::default(); ARP_OUT_CAPACITY],
            len: 0,
        }
    }
}

impl ArpOutBuf {
    pub fn clear(&mut self) {
        self.len = 0;
    }

    pub fn events(&self) -> &[ArpEvent] {
        &self.events[..self.len]
    }

    fn push(&mut self, event: ArpEvent) {
        if self.len < self.events.len() {
            self.events[self.len] = event;
            self.len += 1;
        }
    }
}

#[derive(Clone, Copy, Default)]
struct HeldNote {
    key: i16,
    velocity: f32,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ArpInputAddress {
    pub note_id: i32,
    pub port_index: i16,
    pub channel: i16,
    pub key: i16,
}

impl ArpInputAddress {
    fn matches(self, other: Self) -> bool {
        (self.note_id < 0 || self.note_id == other.note_id)
            && (self.port_index < 0 || self.port_index == other.port_index)
            && (self.channel < 0 || self.channel == other.channel)
            && (self.key < 0 || self.key == other.key)
    }
}

#[derive(Clone, Copy)]
struct HeldInput {
    address: ArpInputAddress,
    down: bool,
}

pub struct ArpEngine {
    phase: f32,
    note_index: isize,
    cursor_key: Option<i16>,
    last_pattern: Option<ArpPattern>,
    current_octave: u8,
    octave_up: bool,
    played: [HeldNote; ARP_MAX_HELD],
    sorted: [HeldNote; ARP_MAX_HELD],
    held_count: usize,
    current_note: Option<ArpEvent>,
    gate_closed: bool,
    note_counter: u32,
    /// Last emitted random MIDI key (post octave). -1 = none yet.
    last_random_key: i16,
    latch: bool,
    inputs: [Option<HeldInput>; ARP_MAX_HELD],
    sustain: bool,
    ended_inputs: [ArpInputAddress; ARP_MAX_HELD],
    ended_count: usize,
}

impl Default for ArpEngine {
    fn default() -> Self {
        Self::new()
    }
}

impl ArpEngine {
    pub fn new() -> Self {
        Self {
            phase: 1.0,
            note_index: -1,
            cursor_key: None,
            last_pattern: None,
            current_octave: 0,
            octave_up: true,
            played: [HeldNote::default(); ARP_MAX_HELD],
            sorted: [HeldNote::default(); ARP_MAX_HELD],
            held_count: 0,
            current_note: None,
            gate_closed: true,
            note_counter: 0,
            last_random_key: -1,
            latch: false,
            inputs: [None; ARP_MAX_HELD],
            sustain: false,
            ended_inputs: [ArpInputAddress::default(); ARP_MAX_HELD],
            ended_count: 0,
        }
    }

    pub fn clear(&mut self) {
        for index in 0..self.inputs.len() {
            if let Some(input) = self.inputs[index] {
                self.queue_input_end(input.address);
            }
        }
        self.phase = 1.0;
        self.note_index = -1;
        self.cursor_key = None;
        self.last_pattern = None;
        self.current_octave = 0;
        self.octave_up = true;
        self.held_count = 0;
        self.current_note = None;
        self.gate_closed = true;
        self.last_random_key = -1;
        self.inputs.fill(None);
    }

    fn queue_input_end(&mut self, address: ArpInputAddress) {
        // Drained after each input/control change; one change removes at most 32 owners.
        if self.ended_count < self.ended_inputs.len() {
            self.ended_inputs[self.ended_count] = address;
            self.ended_count += 1;
        }
    }

    pub fn pop_ended_input(&mut self) -> Option<ArpInputAddress> {
        if self.ended_count == 0 {
            return None;
        }
        self.ended_count -= 1;
        Some(self.ended_inputs[self.ended_count])
    }

    pub fn contains_key(&self, key: i16) -> bool {
        self.played[..self.held_count]
            .iter()
            .any(|note| note.key == key)
    }

    #[cfg(test)]
    pub fn note_on(&mut self, key: i16, velocity: f32) {
        self.note_on_addressed(
            ArpInputAddress {
                note_id: i32::from(key),
                port_index: 0,
                channel: 0,
                key,
            },
            velocity,
        );
    }

    pub fn note_on_addressed(&mut self, address: ArpInputAddress, velocity: f32) {
        let key = address.key;
        if !(0..=127).contains(&key) {
            return;
        }
        if let Some(input) = self
            .inputs
            .iter_mut()
            .flatten()
            .find(|input| input.address == address)
        {
            input.down = true;
            return;
        }
        // A new strike replaces released owners of the same latched pitch.
        if self.latch {
            for index in 0..self.inputs.len() {
                if let Some(input) = self.inputs[index]
                    && !input.down
                    && input.address.key == key
                {
                    self.queue_input_end(input.address);
                    self.inputs[index] = None;
                }
            }
        }
        let present = self.played[..self.held_count]
            .iter()
            .any(|note| note.key == key);
        if !present && self.held_count == ARP_MAX_HELD {
            return;
        }
        let Some(slot) = self.inputs.iter_mut().find(|input| input.is_none()) else {
            return;
        };
        *slot = Some(HeldInput {
            address,
            down: true,
        });
        if !present {
            self.insert_key(key, velocity);
        }
    }

    fn insert_key(&mut self, key: i16, velocity: f32) {
        if self.held_count == 0 {
            self.note_index = -1;
            self.cursor_key = None;
            self.last_pattern = None;
            self.current_octave = 0;
            self.octave_up = true;
            self.phase = 1.0;
            self.last_random_key = -1;
        }
        let note = HeldNote {
            key,
            velocity: if velocity.is_finite() {
                velocity.clamp(0.0, 1.0)
            } else {
                0.0
            },
        };
        self.played[self.held_count] = note;
        let mut insertion = self.held_count;
        while insertion > 0 && self.sorted[insertion - 1].key > key {
            self.sorted[insertion] = self.sorted[insertion - 1];
            insertion -= 1;
        }
        self.sorted[insertion] = note;
        self.held_count += 1;
    }

    #[cfg(test)]
    pub fn note_off(&mut self, key: i16) {
        self.note_off_addressed(ArpInputAddress {
            note_id: -1,
            port_index: -1,
            channel: -1,
            key,
        });
    }

    pub fn note_off_addressed(&mut self, address: ArpInputAddress) {
        self.release_inputs(address, false);
    }

    pub fn choke(&mut self, address: ArpInputAddress) {
        self.release_inputs(address, true);
    }

    fn release_inputs(&mut self, address: ArpInputAddress, choke: bool) {
        for index in 0..self.inputs.len() {
            let Some(mut input) = self.inputs[index] else {
                continue;
            };
            if !address.matches(input.address) {
                continue;
            }
            input.down = false;
            if !choke && (self.latch || self.sustain) {
                self.inputs[index] = Some(input);
            } else {
                self.inputs[index] = None;
                self.queue_input_end(input.address);
                self.remove_unowned_key(input.address.key);
            }
        }
    }

    pub fn set_sustain(&mut self, on: bool) {
        self.sustain = on;
        if !on && !self.latch {
            for index in 0..self.inputs.len() {
                if let Some(input) = self.inputs[index]
                    && !input.down
                {
                    self.inputs[index] = None;
                    self.queue_input_end(input.address);
                    self.remove_unowned_key(input.address.key);
                }
            }
        }
    }

    fn remove_unowned_key(&mut self, key: i16) {
        if self
            .inputs
            .iter()
            .flatten()
            .any(|input| input.address.key == key)
        {
            return;
        }
        let Some(played_index) = self.played[..self.held_count]
            .iter()
            .position(|note| note.key == key)
        else {
            return;
        };
        self.played
            .copy_within(played_index + 1..self.held_count, played_index);
        let sorted_index = self.sorted[..self.held_count]
            .iter()
            .position(|note| note.key == key)
            .unwrap_or(0);
        self.sorted
            .copy_within(sorted_index + 1..self.held_count, sorted_index);
        self.held_count -= 1;
        if self.last_pattern == Some(ArpPattern::AsPlayed)
            && played_index as isize <= self.note_index
        {
            self.note_index -= 1;
        }
        if self.held_count == 0 {
            self.last_random_key = -1;
        }
    }

    pub fn held_count(&self) -> usize {
        self.held_count
    }

    pub fn latch(&self) -> bool {
        self.latch
    }

    pub fn set_latch(&mut self, on: bool) {
        if self.latch && !on {
            // Latch 1->0 edge: drop held pattern. latch flag is set false below.
            self.clear();
        }
        self.latch = on;
    }

    /// Generate one bounded batch and return the number of consumed frames.
    /// Drain `out` and resume unconsumed frames before accepting another input event.
    #[allow(clippy::too_many_arguments)]
    pub fn process_block(
        &mut self,
        frames: usize,
        sample_rate: f32,
        hz: f32,
        gate: f32,
        octaves: u8,
        pattern: ArpPattern,
        rng: &mut u32,
        out: &mut ArpOutBuf,
    ) -> usize {
        out.clear();
        if frames == 0 || !sample_rate.is_finite() || sample_rate <= 0.0 || !hz.is_finite() {
            return frames;
        }
        let hz = hz.clamp(0.0, sample_rate * 8.0);
        if hz <= 0.0 {
            return frames;
        }
        let increment = hz / sample_rate;
        let octaves = octaves.clamp(1, 4);
        let min_gate = (0.01 * hz).clamp(0.0, 0.99);
        let gate = if gate.is_finite() {
            gate.clamp(0.0, 1.0)
        } else {
            0.5
        };
        let gate_phase = min_gate + (1.0 - min_gate) * gate;

        for sample in 0..frames {
            // Leave this sample untouched when its Off/On pairs cannot fit.
            // The caller drains the batch and resumes at the returned frame.
            let required = 2 * (self.phase + 1e-6).floor() as usize + 1;
            if out.len + required > ARP_OUT_CAPACITY {
                return sample;
            }
            while self.phase >= 1.0 - 1e-6 {
                if let Some(note) = self.current_note.take()
                    && !self.gate_closed
                {
                    out.push(ArpEvent {
                        sample_offset: sample_offset(sample),
                        on: false,
                        ..note
                    });
                }
                self.gate_closed = true;
                self.phase = (self.phase - 1.0).max(0.0);
                if self.held_count > 0 {
                    let note = self.next_note(pattern, octaves, rng);
                    let note_id = ARP_NOTE_ID_BASE
                        + (self.note_counter % 100_000)
                            .min(i32::MAX as u32 - ARP_NOTE_ID_BASE as u32)
                            as i32;
                    self.note_counter = self.note_counter.wrapping_add(1);
                    let key = (note.key + 12 * i16::from(self.current_octave)).clamp(0, 127);
                    if matches!(pattern, ArpPattern::Random) {
                        self.last_random_key = key;
                    }
                    let event = ArpEvent {
                        sample_offset: sample_offset(sample),
                        on: true,
                        key,
                        source_key: note.key,
                        velocity: note.velocity,
                        note_id,
                    };
                    out.push(event);
                    self.current_note = Some(event);
                    self.gate_closed = false;
                }
            }
            if !self.gate_closed && self.phase >= gate_phase - 1e-6 {
                if let Some(note) = self.current_note.take() {
                    out.push(ArpEvent {
                        sample_offset: sample_offset(sample),
                        on: false,
                        ..note
                    });
                }
                self.gate_closed = true;
            }
            self.phase += increment;
        }
        frames
    }

    fn next_note(&mut self, pattern: ArpPattern, octaves: u8, rng: &mut u32) -> HeldNote {
        if self.last_pattern != Some(pattern) {
            self.note_index = -1;
            self.cursor_key = None;
            self.current_octave = 0;
            self.octave_up = true;
            self.last_pattern = Some(pattern);
        }
        self.current_octave %= octaves;
        let count = self.held_count;
        let notes = &self.sorted[..count];
        let higher = self
            .cursor_key
            .and_then(|key| notes.iter().find(|note| note.key > key))
            .copied();
        let lower = self
            .cursor_key
            .and_then(|key| notes.iter().rev().find(|note| note.key < key))
            .copied();
        let note = match pattern {
            ArpPattern::Random => {
                // Pick held index + octave until final MIDI key differs from last emit
                // (index-only anti-repeat misses 48@oct1 == 60@oct0).
                let mut note = self.sorted[0];
                for attempt in 0..16 {
                    *rng = rng.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
                    let index = ((*rng >> 16) as usize) % count;
                    *rng = rng.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
                    self.current_octave = ((*rng >> 16) % u32::from(octaves)) as u8;
                    note = self.sorted[index];
                    let key = (note.key + 12 * i16::from(self.current_octave)).clamp(0, 127);
                    if self.last_random_key < 0 || key != self.last_random_key || attempt == 15 {
                        break;
                    }
                }
                note
            }
            ArpPattern::AsPlayed => {
                self.note_index += 1;
                if self.note_index >= count as isize {
                    self.note_index = 0;
                    self.current_octave = (self.current_octave + 1) % octaves;
                }
                self.played[self.note_index as usize]
            }
            ArpPattern::Up => {
                if self.cursor_key.is_none() {
                    notes[0]
                } else if let Some(note) = higher {
                    note
                } else {
                    self.current_octave = (self.current_octave + 1) % octaves;
                    notes[0]
                }
            }
            ArpPattern::Down => {
                if self.cursor_key.is_none() {
                    notes[count - 1]
                } else if let Some(note) = lower {
                    note
                } else {
                    self.current_octave = (self.current_octave + octaves - 1) % octaves;
                    notes[count - 1]
                }
            }
            ArpPattern::UpDown => {
                if self.cursor_key.is_none() {
                    notes[0]
                } else if self.octave_up {
                    if let Some(note) = higher {
                        note
                    } else if self.current_octave + 1 < octaves {
                        self.current_octave += 1;
                        notes[0]
                    } else {
                        self.octave_up = false;
                        if let Some(note) = lower {
                            note
                        } else if self.current_octave > 0 {
                            self.current_octave -= 1;
                            notes[count - 1]
                        } else {
                            notes[0]
                        }
                    }
                } else if let Some(note) = lower {
                    note
                } else if self.current_octave > 0 {
                    self.current_octave -= 1;
                    notes[count - 1]
                } else {
                    self.octave_up = true;
                    if let Some(note) = higher {
                        note
                    } else if self.current_octave + 1 < octaves {
                        self.current_octave += 1;
                        notes[0]
                    } else {
                        notes[0]
                    }
                }
            }
        };
        self.cursor_key = Some(note.key);
        note
    }
}

fn sample_offset(sample: usize) -> u32 {
    u32::try_from(sample).unwrap_or(u32::MAX)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn run(pattern: ArpPattern, keys: &[(i16, f32)], octaves: u8, frames: usize) -> Vec<ArpEvent> {
        let mut engine = ArpEngine::new();
        for &(key, velocity) in keys {
            engine.note_on(key, velocity);
        }
        let mut rng = 1;
        let mut out = ArpOutBuf::default();
        engine.process_block(
            frames, 100.0, 1.0, 1.0, octaves, pattern, &mut rng, &mut out,
        );
        out.events().to_vec()
    }

    fn ons(events: &[ArpEvent]) -> Vec<(u32, i16)> {
        events
            .iter()
            .filter(|event| event.on)
            .map(|event| (event.sample_offset, event.key))
            .collect()
    }

    #[test]
    fn up_pattern_ascends_keys() {
        assert_eq!(
            ons(&run(
                ArpPattern::Up,
                &[(67, 0.7), (60, 0.8), (64, 0.9)],
                1,
                250,
            )),
            [(0, 60), (100, 64), (200, 67)]
        );
    }

    #[test]
    fn arp_regression_up_down_returns_to_lowest_without_repeating_endpoints() {
        let actual = ons(&run(
            ArpPattern::UpDown,
            &[(60, 1.0), (64, 1.0), (67, 1.0)],
            1,
            900,
        ));
        assert_eq!(
            actual.iter().map(|(_, key)| *key).collect::<Vec<_>>(),
            [60, 64, 67, 64, 60, 64, 67, 64, 60]
        );
    }

    #[test]
    fn arp_regression_up_down_crosses_octaves_in_both_directions() {
        let actual = ons(&run(
            ArpPattern::UpDown,
            &[(60, 1.0), (64, 1.0), (67, 1.0)],
            2,
            1200,
        ));
        assert_eq!(
            actual.iter().map(|(_, key)| *key).collect::<Vec<_>>(),
            [60, 64, 67, 72, 76, 79, 76, 72, 67, 64, 60, 64]
        );
    }

    #[test]
    fn arp_regression_chord_edits_preserve_up_cursor() {
        let mut engine = ArpEngine::new();
        for key in [60, 64, 67] {
            engine.note_on(key, 1.0);
        }
        let mut rng = 1;
        assert_eq!(engine.next_note(ArpPattern::Up, 1, &mut rng).key, 60);
        assert_eq!(engine.next_note(ArpPattern::Up, 1, &mut rng).key, 64);
        engine.note_off(60);
        assert_eq!(engine.next_note(ArpPattern::Up, 1, &mut rng).key, 67);
        engine.note_on(60, 1.0);
        assert_eq!(engine.next_note(ArpPattern::Up, 1, &mut rng).key, 60);
    }

    #[test]
    fn chord_edits_preserve_down_and_as_played_successors() {
        for pattern in [ArpPattern::Down, ArpPattern::AsPlayed] {
            let mut engine = ArpEngine::new();
            for key in [67, 64, 60] {
                engine.note_on(key, 1.0);
            }
            let mut rng = 1;
            assert_eq!(engine.next_note(pattern, 1, &mut rng).key, 67);
            assert_eq!(engine.next_note(pattern, 1, &mut rng).key, 64);
            engine.note_off(67);
            assert_eq!(engine.next_note(pattern, 1, &mut rng).key, 60);
        }
    }

    #[test]
    fn up_down_one_pitch_bounces_across_octaves_and_survives_removing_peak() {
        let events = ons(&run(ArpPattern::UpDown, &[(60, 1.0)], 2, 500));
        assert_eq!(
            events.iter().map(|(_, key)| *key).collect::<Vec<_>>(),
            [60, 72, 60, 72, 60]
        );
        let mut engine = ArpEngine::new();
        for key in [60, 64, 67] {
            engine.note_on(key, 1.0);
        }
        let mut rng = 1;
        for expected in [60, 64, 67] {
            assert_eq!(
                engine.next_note(ArpPattern::UpDown, 1, &mut rng).key,
                expected
            );
        }
        engine.note_off(67);
        for expected in [64, 60, 64, 60] {
            assert_eq!(
                engine.next_note(ArpPattern::UpDown, 1, &mut rng).key,
                expected
            );
        }
    }

    #[test]
    fn addressed_owners_match_port_channel_and_wildcards_under_latch_and_pedal() {
        let mut engine = ArpEngine::new();
        let first = ArpInputAddress {
            note_id: 1,
            key: 60,
            port_index: 0,
            channel: 0,
        };
        let second = ArpInputAddress {
            port_index: 1,
            channel: 2,
            ..first
        };
        engine.note_on_addressed(first, 1.0);
        engine.note_on_addressed(second, 1.0);
        engine.note_off_addressed(first);
        assert_eq!(engine.held_count(), 1);
        assert_eq!(engine.pop_ended_input(), Some(first));
        engine.set_sustain(true);
        engine.note_off_addressed(second);
        assert!(engine.pop_ended_input().is_none());
        engine.set_latch(true);
        engine.set_sustain(false);
        assert_eq!(engine.held_count(), 1);
        engine.choke(ArpInputAddress {
            note_id: -1,
            key: -1,
            ..second
        });
        assert_eq!(engine.held_count(), 0);
        assert_eq!(engine.pop_ended_input(), Some(second));
        assert!(engine.pop_ended_input().is_none());
    }

    #[test]
    fn resumed_batches_preserve_every_event_across_block_sizes_and_rates() {
        fn trace(block_size: usize, sr: f32, hz: f32, gate: f32, frames: usize) -> Vec<ArpEvent> {
            let mut engine = ArpEngine::new();
            for key in [60, 64, 67] {
                engine.note_on(key, 1.0);
            }
            let mut rng = 1;
            let mut out = ArpOutBuf::default();
            let mut events = Vec::new();
            let mut offset = 0;
            while offset < frames {
                let consumed = engine.process_block(
                    (frames - offset).min(block_size),
                    sr,
                    hz,
                    gate,
                    2,
                    ArpPattern::UpDown,
                    &mut rng,
                    &mut out,
                );
                assert!(consumed > 0);
                for &event in out.events() {
                    events.push(ArpEvent {
                        sample_offset: event.sample_offset + offset as u32,
                        ..event
                    });
                }
                offset += consumed;
            }
            events
        }
        for (sr, hz, frames) in [
            (48000.0, 48.0, 48000),
            (44100.0, 16.0, 44100),
            (100.0, 800.0, 100),
        ] {
            for gate in [0.0, 0.5, 1.0] {
                let reference = trace(1, sr, hz, gate, frames);
                assert!(!reference.is_empty());
                for block in [7, 128, frames] {
                    assert_eq!(trace(block, sr, hz, gate, frames), reference);
                }
                let mut active = None;
                for event in reference {
                    if event.on {
                        assert!(active.replace(event.note_id).is_none());
                    } else {
                        assert_eq!(active.take(), Some(event.note_id));
                    }
                }
            }
        }
    }

    #[test]
    fn as_played_keeps_press_order() {
        assert_eq!(
            ons(&run(
                ArpPattern::AsPlayed,
                &[(67, 0.7), (60, 0.8), (64, 0.9)],
                1,
                250,
            )),
            [(0, 67), (100, 60), (200, 64)]
        );
    }

    #[test]
    fn gate_emits_off_before_next_on() {
        let mut engine = ArpEngine::new();
        engine.note_on(60, 1.0);
        engine.note_on(62, 0.8);
        let mut rng = 1;
        let mut out = ArpOutBuf::default();
        engine.process_block(150, 100.0, 1.0, 0.5, 1, ArpPattern::Up, &mut rng, &mut out);
        let events = out.events();
        assert_eq!(events.len(), 3);
        assert!(events[0].on);
        assert!(!events[1].on);
        assert!(events[2].on);
        assert!(events[1].sample_offset < events[2].sample_offset);
    }

    #[test]
    fn high_rate_multiple_notes_per_block() {
        let mut engine = ArpEngine::new();
        engine.note_on(60, 1.0);
        let mut rng = 1;
        let mut out = ArpOutBuf::default();
        engine.process_block(100, 100.0, 4.0, 1.0, 1, ArpPattern::Up, &mut rng, &mut out);
        assert_eq!(ons(out.events()).len(), 4);
    }

    #[test]
    fn empty_held_emits_nothing() {
        let mut engine = ArpEngine::new();
        let mut rng = 1;
        let mut out = ArpOutBuf::default();
        engine.process_block(100, 100.0, 1.0, 0.5, 1, ArpPattern::Up, &mut rng, &mut out);
        assert!(out.events().is_empty());
    }

    #[test]
    fn octaves_offset_by_twelve() {
        assert_eq!(
            ons(&run(ArpPattern::Up, &[(60, 1.0)], 2, 150)),
            [(0, 60), (100, 72)]
        );
    }

    #[test]
    fn clear_drops_state() {
        let mut engine = ArpEngine::new();
        engine.note_on(60, 1.0);
        assert_eq!(engine.held_count(), 1);
        engine.clear();
        assert_eq!(engine.held_count(), 0);
        let mut rng = 1;
        let mut out = ArpOutBuf::default();
        engine.process_block(100, 100.0, 1.0, 0.5, 1, ArpPattern::Up, &mut rng, &mut out);
        assert!(out.events().is_empty());
    }

    #[test]
    fn down_pattern_descends_keys() {
        assert_eq!(
            ons(&run(
                ArpPattern::Down,
                &[(67, 0.7), (60, 0.8), (64, 0.9)],
                1,
                250,
            )),
            [(0, 67), (100, 64), (200, 60)]
        );
    }

    #[test]
    fn note_off_removes_key_from_pattern() {
        let mut engine = ArpEngine::new();
        engine.note_on(60, 1.0);
        engine.note_on(64, 0.8);
        engine.note_off(60);
        let mut rng = 1;
        let mut out = ArpOutBuf::default();
        engine.process_block(1, 100.0, 1.0, 1.0, 1, ArpPattern::Up, &mut rng, &mut out);
        assert_eq!(ons(out.events()), [(0, 64)]);
    }

    #[test]
    fn up_down_and_random_emit_held_keys() {
        for pattern in [ArpPattern::UpDown, ArpPattern::Random] {
            let events = run(pattern, &[(60, 1.0), (64, 0.8)], 2, 250);
            assert!(
                ons(&events)
                    .iter()
                    .all(|(_, key)| [60, 64, 72, 76].contains(key))
            );
            assert_eq!(ons(&events).len(), 3);
        }
    }

    #[test]
    fn random_avoids_immediate_same_index_when_count_gt_1() {
        let mut engine = ArpEngine::new();
        engine.note_on(60, 1.0);
        engine.note_on(64, 1.0);
        engine.note_on(67, 1.0);
        let mut rng = 1;
        let mut out = ArpOutBuf::default();
        engine.process_block(
            5000,
            100.0,
            1.0,
            1.0,
            1,
            ArpPattern::Random,
            &mut rng,
            &mut out,
        );
        let keys: Vec<i16> = out
            .events()
            .iter()
            .filter(|e| e.on)
            .map(|e| e.key)
            .collect();
        assert!(keys.len() >= 10);
        assert!(
            keys.windows(2).all(|w| w[0] != w[1]),
            "adjacent random keys must differ when 3 held: {keys:?}"
        );
    }

    #[test]
    fn random_avoids_immediate_same_midi_key_across_octaves() {
        // 48@oct1 and 60@oct0 both sound MIDI 60. Index-only anti-repeat misses that.
        let mut collisions = 0usize;
        for seed in 1u32..200 {
            let mut engine = ArpEngine::new();
            engine.note_on(48, 1.0);
            engine.note_on(60, 1.0);
            let mut rng = seed;
            let mut out = ArpOutBuf::default();
            engine.process_block(
                5_000,
                100.0,
                1.0,
                1.0,
                2,
                ArpPattern::Random,
                &mut rng,
                &mut out,
            );
            let keys: Vec<i16> = out
                .events()
                .iter()
                .filter(|e| e.on)
                .map(|e| e.key)
                .collect();
            assert!(keys.len() >= 10, "seed {seed}: need enough onsets");
            if keys.windows(2).any(|w| w[0] == w[1]) {
                collisions += 1;
            }
        }
        assert_eq!(
            collisions, 0,
            "adjacent random MIDI keys collided on {collisions} seeds"
        );
    }

    #[test]
    fn random_single_key_may_repeat() {
        let mut engine = ArpEngine::new();
        engine.note_on(60, 1.0);
        let mut rng = 1;
        let mut out = ArpOutBuf::default();
        engine.process_block(
            500,
            100.0,
            1.0,
            1.0,
            1,
            ArpPattern::Random,
            &mut rng,
            &mut out,
        );
        let ons: Vec<_> = out.events().iter().filter(|e| e.on).collect();
        assert!(ons.len() >= 2);
        assert!(ons.iter().all(|e| e.key == 60));
    }

    #[test]
    fn tempo_onsets_match_in_seconds_across_sample_rates() {
        let mut onsets_441 = Vec::new();
        let mut onsets_480 = Vec::new();
        for (sr, list) in [
            (44_100.0_f32, &mut onsets_441),
            (48_000.0_f32, &mut onsets_480),
        ] {
            let mut engine = ArpEngine::new();
            engine.note_on(60, 1.0);
            let mut rng = 1;
            let mut out = ArpOutBuf::default();
            engine.process_block(
                sr as usize,
                sr,
                2.0,
                1.0,
                1,
                ArpPattern::Up,
                &mut rng,
                &mut out,
            );
            for e in out.events() {
                if e.on {
                    list.push(e.sample_offset as f32 / sr);
                }
            }
        }
        let n = onsets_441.len().min(onsets_480.len());
        assert!(n >= 2, "need at least 2 onsets, got {n}");
        for i in 0..n {
            assert!(
                (onsets_441[i] - onsets_480[i]).abs() < 1e-3,
                "onset {i} mismatch: 44.1k={} 48k={}",
                onsets_441[i],
                onsets_480[i]
            );
        }
    }

    #[test]
    fn high_hz_gate_always_emits_off_before_next_on() {
        let mut engine = ArpEngine::new();
        engine.note_on(60, 1.0);
        let mut rng = 1;
        let mut out = ArpOutBuf::default();
        let sr = 48_000.0_f32;
        let hz = 5_000.0;
        engine.process_block(
            sr as usize / 10,
            sr,
            hz,
            0.5,
            1,
            ArpPattern::Up,
            &mut rng,
            &mut out,
        );
        let ev = out.events();
        assert!(ev.iter().any(|e| e.on));
        assert!(ev.iter().any(|e| !e.on));
        let mut open = false;
        for e in ev {
            if e.on {
                assert!(
                    !open,
                    "hanging note before off at offset {}",
                    e.sample_offset
                );
                open = true;
            } else {
                open = false;
            }
        }
    }

    #[test]
    fn latch_keeps_keys_after_note_off() {
        let mut engine = ArpEngine::new();
        engine.set_latch(true);
        engine.note_on(60, 1.0);
        engine.note_on(64, 1.0);
        engine.note_off(60);
        engine.note_off(64);
        assert_eq!(engine.held_count(), 2);
        let mut rng = 1;
        let mut out = ArpOutBuf::default();
        engine.process_block(1, 100.0, 1.0, 1.0, 1, ArpPattern::Up, &mut rng, &mut out);
        assert!(!out.events().is_empty());
    }

    #[test]
    fn latch_off_edge_clears_held() {
        let mut engine = ArpEngine::new();
        engine.set_latch(true);
        engine.note_on(60, 1.0);
        engine.note_off(60);
        assert_eq!(engine.held_count(), 1);
        engine.set_latch(false);
        assert_eq!(engine.held_count(), 0);
    }
}
