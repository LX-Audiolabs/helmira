use aura::dsp::delay::DelayLine;

const COMB_MS: [f32; 8] = [29.7, 31.1, 33.7, 35.3, 37.9, 40.1, 42.7, 44.3];
const ALLPASS_MS: [f32; 4] = [4.7, 6.1, 7.3, 9.1];
const FALLBACK_SR: f32 = 44_100.0;

struct Comb {
    delay: DelayLine,
    base_samples: f32,
    delay_samples: f32,
    feedback: f32,
    damping: f32,
    filter_state: f32,
}

impl Comb {
    fn new(sample_rate: f32, delay_ms: f32) -> Self {
        let base_samples = (sample_rate * delay_ms / 1000.0).max(1.0);
        #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
        let capacity = (base_samples * 1.5).ceil() as usize + 2;
        Self {
            delay: DelayLine::new(capacity),
            base_samples,
            delay_samples: base_samples,
            feedback: 0.0,
            damping: 0.5,
            filter_state: 0.0,
        }
    }

    fn set_size(&mut self, scale: f32) {
        self.delay_samples = self.base_samples * scale;
    }

    fn set_time(&mut self, decay_seconds: f32, sample_rate: f32) {
        self.feedback = 10.0_f32.powf(-3.0 * self.delay_samples / (sample_rate * decay_seconds));
    }

    fn process(&mut self, input: f32) -> f32 {
        let delayed = self.delay.read(self.delay_samples);
        self.filter_state += (1.0 - self.damping) * (delayed - self.filter_state);
        self.delay.write(input + self.filter_state * self.feedback);
        delayed
    }
}

struct Allpass {
    delay: DelayLine,
    base_samples: f32,
    delay_samples: f32,
}

impl Allpass {
    fn new(sample_rate: f32, delay_ms: f32) -> Self {
        let base_samples = (sample_rate * delay_ms / 1000.0).max(1.0);
        #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
        let capacity = (base_samples * 1.5).ceil() as usize + 2;
        Self {
            delay: DelayLine::new(capacity),
            base_samples,
            delay_samples: base_samples,
        }
    }

    fn set_size(&mut self, scale: f32) {
        self.delay_samples = self.base_samples * scale;
    }

    fn process(&mut self, input: f32) -> f32 {
        const FEEDBACK: f32 = 0.5;
        let delayed = self.delay.read(self.delay_samples);
        let output = delayed - FEEDBACK * input;
        self.delay.write(input + FEEDBACK * output);
        output
    }
}

struct Channel {
    combs: [Comb; 8],
    allpasses: [Allpass; 4],
}

impl Channel {
    fn new(sample_rate: f32, offset_ms: f32) -> Self {
        Self {
            combs: std::array::from_fn(|i| Comb::new(sample_rate, COMB_MS[i] + offset_ms)),
            allpasses: std::array::from_fn(|i| {
                Allpass::new(sample_rate, ALLPASS_MS[i] + offset_ms * 0.5)
            }),
        }
    }

    fn set_size(&mut self, scale: f32) {
        for comb in &mut self.combs {
            comb.set_size(scale);
        }
        for allpass in &mut self.allpasses {
            allpass.set_size(scale);
        }
    }

    fn set_time(&mut self, decay_seconds: f32, sample_rate: f32) {
        for comb in &mut self.combs {
            comb.set_time(decay_seconds, sample_rate);
        }
    }

    fn set_damping(&mut self, damping: f32) {
        for comb in &mut self.combs {
            comb.damping = damping;
        }
    }

    fn process(&mut self, input: f32) -> f32 {
        let mut wet = self
            .combs
            .iter_mut()
            .map(|comb| comb.process(input))
            .sum::<f32>()
            * 0.125;
        for allpass in &mut self.allpasses {
            wet = allpass.process(wet);
        }
        if wet.is_finite() { wet } else { 0.0 }
    }
}

pub(crate) struct BusReverb {
    sample_rate: f32,
    left: Channel,
    right: Channel,
}

impl BusReverb {
    pub(crate) fn new(sample_rate: f32) -> Self {
        let sample_rate = if sample_rate.is_finite() && sample_rate > 2.1 {
            sample_rate.min(768_000.0)
        } else {
            FALLBACK_SR
        };
        let mut reverb = Self {
            sample_rate,
            left: Channel::new(sample_rate, 0.0),
            right: Channel::new(sample_rate, 0.73),
        };
        reverb.set_damping(0.5);
        reverb.set_size(0.5);
        reverb.set_time(0.9);
        reverb
    }

    pub(crate) fn set_size(&mut self, size: f32) {
        let size = if size.is_finite() {
            size.clamp(0.0, 1.0)
        } else {
            0.5
        };
        let scale = 0.5 + size;
        self.left.set_size(scale);
        self.right.set_size(scale);
    }

    pub(crate) fn set_time(&mut self, value: f32) {
        let value = if value.is_finite() {
            value.clamp(0.8, 1.0)
        } else {
            0.9
        };
        let normalized = (value - 0.8) * 5.0;
        // 0.8…1.0 maps to 0.3…5.7 s; ID 174 range is opened in the next task.
        let decay_seconds = 0.3 + 5.4 * normalized;
        self.left.set_time(decay_seconds, self.sample_rate);
        self.right.set_time(decay_seconds, self.sample_rate);
    }

    pub(crate) fn set_damping(&mut self, damping: f32) {
        let damping = if damping.is_finite() {
            damping.clamp(0.0, 1.0)
        } else {
            0.5
        };
        self.left.set_damping(damping);
        self.right.set_damping(damping);
    }

    pub(crate) fn process_lr(&mut self, left: f32, right: f32) -> (f32, f32) {
        (self.left.process(left), self.right.process(right))
    }
}
