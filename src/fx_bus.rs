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
        // shortcut: denorm flush relies on AURA CLAP/VST3/LV2 FtzDazGuard at callback edge.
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
    width: f32,
    width_target: f32,
    width_coefficient: f32,
    width_initialized: bool,
    /// Last applied UI/map values; skip powdery set_* work when unchanged.
    cached_size: f32,
    cached_time: f32,
    cached_damping: f32,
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
            width: 1.0,
            width_target: 1.0,
            width_coefficient: 1.0 - (-1.0 / (sample_rate * 0.01)).exp(),
            width_initialized: false,
            // Force first set_* to apply.
            cached_size: f32::NAN,
            cached_time: f32::NAN,
            cached_damping: f32::NAN,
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
        if self.cached_size == size {
            return;
        }
        self.cached_size = size;
        let scale = 0.5 + size;
        self.left.set_size(scale);
        self.right.set_size(scale);
        // Size changes delay lengths → time coeffs must refresh.
        if self.cached_time.is_finite() {
            let decay_seconds = 0.3 + 2.7 * self.cached_time;
            self.left.set_time(decay_seconds, self.sample_rate);
            self.right.set_time(decay_seconds, self.sample_rate);
        }
    }

    pub(crate) fn set_time(&mut self, value: f32) {
        let value = if value.is_finite() {
            value.clamp(0.0, 1.0)
        } else {
            0.85
        };
        if self.cached_time == value {
            return;
        }
        self.cached_time = value;
        // ID 174 maps 0…1 to a 0.3…3.0 s T60 range.
        let decay_seconds = 0.3 + 2.7 * value;
        self.left.set_time(decay_seconds, self.sample_rate);
        self.right.set_time(decay_seconds, self.sample_rate);
    }

    pub(crate) fn set_damping(&mut self, damping: f32) {
        let damping = if damping.is_finite() {
            damping.clamp(0.0, 1.0)
        } else {
            0.5
        };
        if self.cached_damping == damping {
            return;
        }
        self.cached_damping = damping;
        self.left.set_damping(damping);
        self.right.set_damping(damping);
    }

    pub(crate) fn set_width(&mut self, percent: f32) {
        self.width_target = if percent.is_finite() {
            percent.clamp(0.0, 150.0) * 0.01
        } else {
            1.0
        };
        if !self.width_initialized {
            self.width = self.width_target;
            self.width_initialized = true;
        }
    }

    pub(crate) fn process_lr(&mut self, left: f32, right: f32) -> (f32, f32) {
        // Feed both independent tanks without changing their feedback or decay.
        let wet_l = self.left.process(0.75 * left + 0.25 * right);
        let wet_r = self.right.process(0.25 * left + 0.75 * right);
        let delta = self.width_target - self.width;
        let next_width = self.width + self.width_coefficient * delta;
        // Snap when f32 rounding prevents further progress, including at high sample rates.
        if delta.abs() < 1e-6 || next_width == self.width {
            self.width = self.width_target;
        } else {
            self.width = next_width;
        }
        // Width acts only on the allpass outputs, before the caller's dry/wet mix.
        if self.width == 1.0 {
            return (wet_l, wet_r);
        }
        let mid = 0.5 * wet_l + 0.5 * wet_r;
        let side = (0.5 * wet_l - 0.5 * wet_r) * self.width;
        (mid + side, mid - side)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use aura::dsp::fx::FtzDazGuard;

    #[test]
    fn reverb_width_automation_smooths_and_rejects_nonfinite_controls() {
        for sr in [44_100.0, 48_000.0, 96_000.0] {
            let mut reverb = BusReverb::new(sr);
            reverb.set_width(0.0);
            reverb.set_width(150.0);
            let _ = reverb.process_lr(1.0, 0.0);
            assert!(reverb.width > 0.0 && reverb.width < 0.01);
            for _ in 0..96_000 {
                let _ = reverb.process_lr(0.0, 0.0);
            }
            assert_eq!(reverb.width, 1.5);
            for invalid in [f32::NAN, f32::INFINITY, f32::NEG_INFINITY] {
                reverb.set_width(invalid);
                assert_eq!(reverb.width_target, 1.0);
                let (l, r) = reverb.process_lr(0.0, 0.0);
                assert!(l.is_finite() && r.is_finite());
            }
        }
    }

    #[test]
    fn reverb_hard_panned_input_excites_both_tanks() {
        for left_input in [true, false] {
            let mut reverb = BusReverb::new(48_000.0);
            let mut energy = [0.0; 2];
            for index in 0..8000 {
                let impulse = if index == 0 { 1.0 } else { 0.0 };
                let (l, r) = if left_input {
                    (impulse, 0.0)
                } else {
                    (0.0, impulse)
                };
                let (l, r) = reverb.process_lr(l, r);
                energy[0] += l * l;
                energy[1] += r * r;
            }
            assert!(energy[0] > 1e-6 && energy[1] > 1e-6, "{energy:?}");
        }
    }

    #[test]
    fn reverb_centered_input_preserves_previous_tank_response() {
        let mut reverb = BusReverb::new(48_000.0);
        let mut left = Channel::new(48_000.0, 0.0);
        let mut right = Channel::new(48_000.0, 0.73);
        for channel in [&mut left, &mut right] {
            channel.set_size(1.0);
            channel.set_damping(0.5);
            channel.set_time(2.73, 48_000.0);
        }
        for index in 0..8000 {
            let input = if index == 0 { 1.0 } else { 0.0 };
            let (l, r) = reverb.process_lr(input, input);
            assert!((l - left.process(input)).abs() < 1e-7);
            assert!((r - right.process(input)).abs() < 1e-7);
        }
    }

    #[test]
    fn comb_filter_state_clears_under_ftz_guard() {
        // Host CLAP path enables FTZ/DAZ once per callback; product no longer soft-flushes.
        let _ftz = FtzDazGuard::new();
        let mut comb = Comb::new(44_100.0, 29.7);
        comb.damping = 0.5;
        comb.filter_state = 1.0e-40;
        let _ = comb.process(0.0);
        assert_eq!(comb.filter_state, 0.0);
    }

    #[test]
    fn reverb_param_setters_skip_when_unchanged() {
        let mut reverb = BusReverb::new(48_000.0);
        reverb.set_size(0.5);
        reverb.set_time(0.9);
        reverb.set_damping(0.5);
        let fb_before = reverb.left.combs[0].feedback;
        let damp_before = reverb.left.combs[0].damping;
        let delay_before = reverb.left.combs[0].delay_samples;
        reverb.set_size(0.5);
        reverb.set_time(0.9);
        reverb.set_damping(0.5);
        assert_eq!(reverb.left.combs[0].feedback.to_bits(), fb_before.to_bits());
        assert_eq!(
            reverb.left.combs[0].damping.to_bits(),
            damp_before.to_bits()
        );
        assert_eq!(
            reverb.left.combs[0].delay_samples.to_bits(),
            delay_before.to_bits()
        );
        reverb.set_time(0.5);
        assert_ne!(reverb.left.combs[0].feedback.to_bits(), fb_before.to_bits());
    }

    #[test]
    fn reverb_size_change_refreshes_time_coeffs() {
        let mut reverb = BusReverb::new(48_000.0);
        reverb.set_time(0.9);
        let fb_small = reverb.left.combs[0].feedback;
        reverb.set_size(1.0);
        let fb_large = reverb.left.combs[0].feedback;
        assert_ne!(fb_small.to_bits(), fb_large.to_bits());
        assert!(reverb.left.combs[0].delay_samples > reverb.left.combs[0].base_samples);
    }
}
