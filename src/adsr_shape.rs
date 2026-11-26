//! Surge-style concave/convex mapping for AURA linear ADSR stages.
//!
//! Shape `k` ∈ [−1, +1]: 0 = linear, + = convex (slow start), − = concave
//! (fast start). Mapping is `lerp(start, end, curve(u, k))` with `u` the
//! linear stage phase. Sustain is a hold. No alloc; `k≈0` skips `powf`.

use aura::dsp::envelope::{Adsr, EnvelopeState};

const LINEAR_EPS: f32 = 1.0e-4;

#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct StageShapes {
    pub attack: f32,
    pub decay: f32,
    pub release: f32,
}

#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct EnvShapeTrack {
    pub was_release: bool,
    pub release_start: f32,
}

pub(crate) fn curve(u: f32, k: f32) -> f32 {
    let u = if u.is_finite() {
        u.clamp(0.0, 1.0)
    } else {
        0.0
    };
    let k = if k.is_finite() {
        k.clamp(-1.0, 1.0)
    } else {
        0.0
    };
    if k.abs() < LINEAR_EPS {
        return u;
    }
    if u <= 0.0 {
        return 0.0;
    }
    if u >= 1.0 {
        return 1.0;
    }
    let p = 1.0 + 3.0 * k.abs();
    if k > 0.0 {
        u.powf(p)
    } else {
        1.0 - (1.0 - u).powf(p)
    }
}

pub(crate) fn map_adsr(
    state: EnvelopeState,
    linear: f32,
    sustain: f32,
    release_start: f32,
    shapes: StageShapes,
) -> f32 {
    let linear = if linear.is_finite() {
        linear.clamp(0.0, 1.0)
    } else {
        0.0
    };
    match state {
        EnvelopeState::Idle => 0.0,
        EnvelopeState::Sustain => linear,
        EnvelopeState::Attack => curve(linear, shapes.attack),
        EnvelopeState::Decay => {
            let sustain = if sustain.is_finite() {
                sustain.clamp(0.0, 1.0)
            } else {
                0.0
            };
            let span = 1.0 - sustain;
            if span.abs() < 1e-6 {
                sustain
            } else {
                let u = ((1.0 - linear) / span).clamp(0.0, 1.0);
                1.0 - curve(u, shapes.decay) * span
            }
        }
        EnvelopeState::Release => {
            let start = if release_start.is_finite() {
                release_start.clamp(0.0, 1.0)
            } else {
                0.0
            };
            if start <= 1e-6 {
                return 0.0;
            }
            let u = (1.0 - linear / start).clamp(0.0, 1.0);
            start * (1.0 - curve(u, shapes.release))
        }
        _ => linear,
    }
}

pub(crate) fn next_shaped(env: &mut Adsr, shapes: StageShapes, track: &mut EnvShapeTrack) -> f32 {
    let linear = env.next_value();
    let state = env.state();
    if state == EnvelopeState::Release && !track.was_release {
        track.release_start = linear;
        track.was_release = true;
    } else if state != EnvelopeState::Release {
        track.was_release = false;
    }
    let out = map_adsr(
        state,
        linear,
        env.sustain_level,
        track.release_start,
        shapes,
    );
    if out.is_finite() { out } else { 0.0 }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn curve_zero_is_identity() {
        for u in [0.0, 0.25, 0.5, 0.75, 1.0] {
            assert_eq!(curve(u, 0.0), u);
            assert!((curve(u, 1.0e-5) - u).abs() < 1e-6);
        }
    }

    #[test]
    fn curve_pins_endpoints() {
        for k in [-1.0, -0.5, 0.0, 0.5, 1.0] {
            assert_eq!(curve(0.0, k), 0.0);
            assert_eq!(curve(1.0, k), 1.0);
        }
    }

    #[test]
    fn convex_lags_midpoint() {
        let mid = curve(0.5, 1.0);
        assert!(mid < 0.4, "convex mid={mid}");
    }

    #[test]
    fn concave_leads_midpoint() {
        let mid = curve(0.5, -1.0);
        assert!(mid > 0.6, "concave mid={mid}");
    }

    #[test]
    fn map_adsr_linear_is_passthrough() {
        let shapes = StageShapes::default();
        assert_eq!(map_adsr(EnvelopeState::Attack, 0.3, 0.5, 0.8, shapes), 0.3);
        assert_eq!(map_adsr(EnvelopeState::Decay, 0.7, 0.4, 0.8, shapes), 0.7);
        assert_eq!(map_adsr(EnvelopeState::Sustain, 0.4, 0.4, 0.8, shapes), 0.4);
        assert_eq!(map_adsr(EnvelopeState::Release, 0.2, 0.4, 0.8, shapes), 0.2);
        assert_eq!(map_adsr(EnvelopeState::Idle, 0.0, 0.4, 0.8, shapes), 0.0);
    }

    #[test]
    fn nan_and_inf_shape_fall_back_to_linear() {
        assert_eq!(curve(0.4, f32::NAN), 0.4);
        assert_eq!(curve(0.4, f32::INFINITY), 0.4);
        assert_eq!(curve(0.4, f32::NEG_INFINITY), 0.4);
    }

    #[test]
    fn next_shaped_linear_matches_adsr() {
        let mut linear = Adsr::from_host(0.01, 0.02, 0.5, 0.03, 48_000.0);
        let mut shaped = linear.clone();
        linear.gate_on();
        shaped.gate_on();
        let mut track = EnvShapeTrack::default();
        let shapes = StageShapes::default();
        for _ in 0..2_000 {
            let a = linear.next_value();
            let b = next_shaped(&mut shaped, shapes, &mut track);
            assert!((a - b).abs() < 1e-6);
        }
        linear.gate_off();
        shaped.gate_off();
        for _ in 0..3_000 {
            let a = linear.next_value();
            let b = next_shaped(&mut shaped, shapes, &mut track);
            assert!((a - b).abs() < 1e-6);
        }
    }

    #[test]
    fn convex_attack_lags_linear_at_half() {
        let mut linear = Adsr::from_host(1.0, 0.0, 1.0, 0.0, 1_000.0);
        let mut shaped = linear.clone();
        linear.gate_on();
        shaped.gate_on();
        let mut track = EnvShapeTrack::default();
        let shapes = StageShapes {
            attack: 1.0,
            decay: 0.0,
            release: 0.0,
        };
        let mut last_linear = 0.0;
        let mut last_shaped = 0.0;
        for _ in 0..500 {
            last_linear = linear.next_value();
            last_shaped = next_shaped(&mut shaped, shapes, &mut track);
        }
        assert!((last_linear - 0.5).abs() < 0.002);
        assert!(
            last_shaped < 0.2,
            "convex attack at half should stay low, got {last_shaped}"
        );
    }
}
