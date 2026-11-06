//! Helmira CLAP skeleton. DSP migration has not started; output is silent.

use std::sync::Arc;

use aura::prelude::*;

mod editor;

#[derive(Params)]
pub struct HelmiraParams {
    // Reserved output scaler. Not Helm `volume` (quadratic 0..1.4143, default 0.707).
    #[param(id = 1, name = "Master", range = "linear(0, 1)", default = 0.8)]
    pub master: FloatParam,

    #[param(id = 2, name = "Amp Attack", range = "linear(0, 4)", default = 0.109545, unit = "s")]
    pub amp_attack: FloatParam,

    #[param(id = 3, name = "Amp Decay", range = "linear(0, 4)", default = 1.5, unit = "s")]
    pub amp_decay: FloatParam,

    #[param(id = 4, name = "Amp Sustain", range = "linear(0, 1)", default = 1.0)]
    pub amp_sustain: FloatParam,

    #[param(id = 5, name = "Amp Release", range = "linear(0, 4)", default = 0.3, unit = "s")]
    pub amp_release: FloatParam,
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
    fn first_voice_params_match_helm_amp_defaults() {
        let params = HelmiraParams::default();
        assert_eq!(params.get_plain(1), Some(0.8));
        assert_eq!(params.get_plain(2), Some(0.109545));
        assert_eq!(params.get_plain(3), Some(1.5));
        assert_eq!(params.get_plain(4), Some(1.0));
        assert_eq!(params.get_plain(5), Some(0.3));

        let infos = params.param_infos();
        let info = |id: u32| {
            *infos
                .iter()
                .find(|info| info.id == id)
                .unwrap_or_else(|| panic!("missing param id {id}"))
        };

        assert!(info(1).name.contains("Master"));
        assert_eq!(info(1).range.min(), 0.0);
        assert_eq!(info(1).range.max(), 1.0);

        assert_eq!(info(2).name, "Amp Attack");
        assert_eq!(info(2).range.min(), 0.0);
        assert_eq!(info(2).range.max(), 4.0);
        assert_eq!(info(2).unit, ParamUnit::Seconds);

        assert_eq!(info(3).name, "Amp Decay");
        assert_eq!(info(3).range.min(), 0.0);
        assert_eq!(info(3).range.max(), 4.0);
        assert_eq!(info(3).unit, ParamUnit::Seconds);

        assert_eq!(info(4).name, "Amp Sustain");
        assert_eq!(info(4).range.min(), 0.0);
        assert_eq!(info(4).range.max(), 1.0);

        assert_eq!(info(5).name, "Amp Release");
        assert_eq!(info(5).range.min(), 0.0);
        assert_eq!(info(5).range.max(), 4.0);
        assert_eq!(info(5).unit, ParamUnit::Seconds);
    }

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
