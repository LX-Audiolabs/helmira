use std::sync::Arc;

use aura::prelude::*;
use aura_editor::typed::{LxPluginContext, LxSlintEditor};

use crate::HelmiraParams;

slint::include_modules!();

pub fn create_editor(params: Arc<HelmiraParams>) -> Option<Box<dyn Editor>> {
    Some(Box::new(LxSlintEditor::new(
        params,
        (1100, 740),
        |ctx| {
            let ui = AppWindow::new().expect("create Helmira window");
            macro_rules! bind {
                ($callback:ident, $id:literal) => {
                    ui.$callback(automation_handler(ctx.clone(), $id));
                };
            }
            bind!(on_master_changed, 1);
            bind!(on_osc1_vol_changed, 6);
            bind!(on_osc1_transpose_changed, 7);
            bind!(on_osc1_tune_changed, 8);
            bind!(on_osc1_wave_changed, 9);
            bind!(on_osc2_vol_changed, 10);
            bind!(on_osc2_transpose_changed, 11);
            bind!(on_osc2_tune_changed, 12);
            bind!(on_osc2_wave_changed, 13);
            bind!(on_sub_vol_changed, 14);
            bind!(on_sub_octave_changed, 16);
            bind!(on_noise_vol_changed, 17);
            bind!(on_cross_mod_changed, 18);
            bind!(on_feedback_amt_changed, 19);
            bind!(on_feedback_transpose_changed, 20);
            bind!(on_feedback_tune_changed, 21);
            bind!(on_osc1_uni_voices_changed, 22);
            bind!(on_osc1_uni_detune_changed, 23);
            bind!(on_osc1_harm_changed, 24);
            bind!(on_osc2_uni_voices_changed, 25);
            bind!(on_osc2_uni_detune_changed, 26);
            bind!(on_osc2_harm_changed, 27);
            bind!(on_fil_a_changed, 32);
            bind!(on_fil_d_changed, 33);
            bind!(on_fil_s_changed, 34);
            bind!(on_fil_r_changed, 35);
            bind!(on_fil_env_depth_changed, 36);
            bind!(on_amp_a_changed, 2);
            bind!(on_amp_d_changed, 3);
            bind!(on_amp_s_changed, 4);
            bind!(on_amp_r_changed, 5);
            bind!(on_filter_on_changed, 142);
            bind!(on_cutoff_changed, 143);
            bind!(on_resonance_changed, 144);
            bind!(on_keytrack_changed, 145);
            bind!(on_blend_changed, 146);
            bind!(on_drive_changed, 147);
            bind!(on_style_changed, 148);
            bind!(on_shelf_changed, 149);
            bind!(on_osc1_spread_changed, 175);
            bind!(on_osc2_spread_changed, 176);
            ui
        },
        |ui, ctx| {
            macro_rules! sync {
                ($get:ident, $set:ident, $id:literal) => {
                    sync_plain(ui.$get(), ctx, $id, |value| ui.$set(value));
                };
            }
            sync!(get_master, set_master, 1);
            sync!(get_osc1_vol, set_osc1_vol, 6);
            sync!(get_osc1_transpose, set_osc1_transpose, 7);
            sync!(get_osc1_tune, set_osc1_tune, 8);
            sync!(get_osc1_wave, set_osc1_wave, 9);
            sync!(get_osc2_vol, set_osc2_vol, 10);
            sync!(get_osc2_transpose, set_osc2_transpose, 11);
            sync!(get_osc2_tune, set_osc2_tune, 12);
            sync!(get_osc2_wave, set_osc2_wave, 13);
            sync!(get_sub_vol, set_sub_vol, 14);
            sync!(get_sub_octave, set_sub_octave, 16);
            sync!(get_noise_vol, set_noise_vol, 17);
            sync!(get_cross_mod, set_cross_mod, 18);
            sync!(get_feedback_amt, set_feedback_amt, 19);
            sync!(get_feedback_transpose, set_feedback_transpose, 20);
            sync!(get_feedback_tune, set_feedback_tune, 21);
            sync!(get_osc1_uni_voices, set_osc1_uni_voices, 22);
            sync!(get_osc1_uni_detune, set_osc1_uni_detune, 23);
            sync!(get_osc1_harm, set_osc1_harm, 24);
            sync!(get_osc2_uni_voices, set_osc2_uni_voices, 25);
            sync!(get_osc2_uni_detune, set_osc2_uni_detune, 26);
            sync!(get_osc2_harm, set_osc2_harm, 27);
            sync!(get_fil_a, set_fil_a, 32);
            sync!(get_fil_d, set_fil_d, 33);
            sync!(get_fil_s, set_fil_s, 34);
            sync!(get_fil_r, set_fil_r, 35);
            sync!(get_fil_env_depth, set_fil_env_depth, 36);
            sync!(get_amp_a, set_amp_a, 2);
            sync!(get_amp_d, set_amp_d, 3);
            sync!(get_amp_s, set_amp_s, 4);
            sync!(get_amp_r, set_amp_r, 5);
            sync!(get_filter_on, set_filter_on, 142);
            sync!(get_cutoff, set_cutoff, 143);
            sync!(get_resonance, set_resonance, 144);
            sync!(get_keytrack, set_keytrack, 145);
            sync!(get_blend, set_blend, 146);
            sync!(get_drive, set_drive, 147);
            sync!(get_style, set_style, 148);
            sync!(get_shelf, set_shelf, 149);
            sync!(get_osc1_spread, set_osc1_spread, 175);
            sync!(get_osc2_spread, set_osc2_spread, 176);
        },
    )))
}

fn automation_handler(
    ctx: LxPluginContext<HelmiraParams>,
    id: u32,
) -> impl Fn(f32) + Send + Sync + 'static {
    let range = ctx
        .params
        .param_infos()
        .into_iter()
        .find(|info| info.id == id)
        .expect("editor parameter ID exists")
        .range;
    move |value| ctx.automate(id, range.normalize(f64::from(value)))
}

fn sync_plain(
    current: f32,
    ctx: &LxPluginContext<HelmiraParams>,
    id: u32,
    set: impl FnOnce(f32),
) {
    #[allow(clippy::cast_possible_truncation)]
    let value = ctx.get_param_plain(id) as f32;
    if value.is_finite() && (value - current).abs() > 1.0e-4 {
        set(value);
    }
}
