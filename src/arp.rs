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

pub struct ArpEngine {
    phase: f32,
    note_index: isize,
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
        }
    }

    pub fn clear(&mut self) {
        self.phase = 1.0;
        self.note_index = -1;
        self.current_octave = 0;
        self.octave_up = true;
        self.held_count = 0;
        self.current_note = None;
        self.gate_closed = true;
        self.last_random_key = -1;
    }

    pub fn note_on(&mut self, key: i16, velocity: f32) {
        if !(0..=127).contains(&key)
            || self.held_count >= ARP_MAX_HELD
            || self.played[..self.held_count]
                .iter()
                .any(|note| note.key == key)
        {
            return;
        }
        if self.held_count == 0 {
            self.note_index = -1;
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

    pub fn note_off(&mut self, key: i16) {
        if self.latch {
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
        if self.held_count == 0 {
            self.last_random_key = -1;
        }
        if self.note_index >= self.held_count as isize {
            self.note_index = -1;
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
    ) {
        out.clear();
        if frames == 0 || !sample_rate.is_finite() || sample_rate <= 0.0 || !hz.is_finite() {
            return;
        }
        let hz = hz.clamp(0.0, sample_rate * 8.0);
        if hz <= 0.0 {
            return;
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
    }

    fn next_note(&mut self, pattern: ArpPattern, octaves: u8, rng: &mut u32) -> HeldNote {
        let count = self.held_count;
        match pattern {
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
            ArpPattern::Up | ArpPattern::AsPlayed => {
                if pattern == ArpPattern::Up {
                    self.octave_up = true;
                }
                self.note_index += 1;
                if self.note_index >= count as isize {
                    self.note_index = 0;
                    self.current_octave = (self.current_octave + 1) % octaves;
                }
                let notes = if pattern == ArpPattern::Up {
                    &self.sorted
                } else {
                    &self.played
                };
                notes[self.note_index as usize]
            }
            ArpPattern::Down => {
                self.octave_up = false;
                self.note_index += 1;
                if self.note_index >= count as isize {
                    self.note_index = 0;
                    self.current_octave = (self.current_octave + octaves - 1) % octaves;
                }
                self.sorted[count - 1 - self.note_index as usize]
            }
            ArpPattern::UpDown => {
                if self.note_index < 0 {
                    self.note_index = 0;
                } else if self.octave_up && self.note_index + 1 < count as isize {
                    self.note_index += 1;
                } else if !self.octave_up && self.note_index > 0 {
                    self.note_index -= 1;
                } else if self.octave_up && self.current_octave + 1 < octaves {
                    self.current_octave += 1;
                    self.note_index = 0;
                } else if !self.octave_up && self.current_octave > 0 {
                    self.current_octave -= 1;
                    self.note_index = count as isize - 1;
                } else {
                    self.octave_up = !self.octave_up;
                    self.note_index = if self.octave_up {
                        1_isize.min(isize::try_from(count - 1).unwrap_or(0))
                    } else {
                        (count as isize - 2).max(0)
                    };
                }
                let index = if self.octave_up {
                    self.note_index as usize
                } else {
                    count - 1 - self.note_index as usize
                };
                self.sorted[index]
            }
        }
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
