//! Helmira CLAP skeleton. DSP migration has not started; output is silent.

use std::sync::Arc;

use aura::prelude::*;

mod editor;

#[derive(Params)]
pub struct HelmiraParams {
    // Reserved for the future DSP output stage; the skeleton remains silent.
    #[param(id = 1, name = "Master", range = "linear(0, 1)", default = 0.8)]
    pub master: FloatParam,
}

pub struct Helmira;

impl PluginLogic for Helmira {
    type Params = HelmiraParams;
    type DspState = ();

    fn info() -> PluginInfo {
        let mut info = PluginInfo::new(
            "Helmira",
            "LX Audiolabs",
            env!("CARGO_PKG_VERSION"),
            "helmira",
        );
        info.clap_id = "com.lx-audiolabs.helmira";
        info.category = PluginCategory::Instrument;
        info.accepts_midi_in = true;
        info.midi_input_dialect = aura::MidiDialect::Clap;
        info
    }

    fn bus_layouts() -> Vec<BusLayout> {
        vec![BusLayout::output_only(ChannelConfig::Stereo)]
    }

    fn init(_: &Self::Params, _: f64) -> Self::DspState {}

    fn reset(_: &mut Self::DspState, _: &Self::Params, _: &AudioConfig) {}

    fn process(
        _: &mut Self::DspState,
        _: &Self::Params,
        buffer: &mut AudioBuffer<'_, f32>,
        _: &mut ProcessContext,
    ) -> ProcessStatus {
        for channel in 0..buffer.num_outputs() {
            buffer.output(channel).fill(0.0);
        }
        ProcessStatus::Continue
    }

    fn editor(params: Arc<Self::Params>) -> Option<Box<dyn Editor>> {
        editor::create_editor(params)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn skeleton_clears_stereo_output() {
        let params = HelmiraParams::default();
        let input = [0.0f32; 16];
        let mut left = [1.0f32; 16];
        let mut right = [1.0f32; 16];
        let mut outputs = [&mut left[..], &mut right[..]];
        let mut buffer = AudioBuffer::from_slices_checked(&[], &mut outputs, input.len());
        let mut context = ProcessContext::new(48_000.0, input.len());
        assert!(matches!(
            Helmira::process(&mut (), &params, &mut buffer, &mut context),
            ProcessStatus::Continue
        ));
        assert!(left.iter().chain(right.iter()).all(|sample| *sample == 0.0));
    }
}

#[cfg(feature = "clap")]
aura::export!(Helmira);
