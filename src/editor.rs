use std::sync::atomic::Ordering;
use std::sync::{Arc, Mutex};
use std::{
    cell::{Cell, RefCell},
    path::PathBuf,
    rc::Rc,
};

use aura::prelude::*;
use aura_editor::typed::{LxPluginContext, LxSlintEditor};
use aura_editor::ui_zoom::{UiZoom, apply_ui_zoom};

use crate::HelmiraParams;
use crate::{file_dialog, preset};

#[cfg(test)]
mod mod_route_editor_tests {
    use super::*;

    #[test]
    fn route_slot_picker_prefers_matching_route_then_free_slot() {
        let mut plains = [(0.0, 0.0, 0.0); 16];
        plains[0] = (2.0, 7.0, 0.5);
        plains[1] = (1.0, 3.0, 0.0);
        let mut cursor = 0;
        assert_eq!(pick_route_slot(&plains, 2, 7, &mut cursor), 0);
        assert_eq!(pick_route_slot(&plains, 4, 8, &mut cursor), 1);
    }

    #[test]
    fn full_route_table_overwrites_in_ring_order() {
        let plains = [(0.0, 0.0, 0.5); 16];
        let mut cursor = 0;
        assert_eq!(pick_route_slot(&plains, 4, 8, &mut cursor), 0);
        assert_eq!(pick_route_slot(&plains, 4, 8, &mut cursor), 1);
    }

    #[test]
    fn zero_amount_clears_all_route_plains() {
        assert_eq!(
            write_route_plains(3, 4, 8, 0.0),
            [(63, 0.0), (64, 0.0), (65, 0.0)]
        );
    }

    #[test]
    fn route_plain_updates_write_all_three_params() {
        let params = HelmiraParams::default();
        for (id, plain) in write_route_plains(2, 3, 8, -0.25) {
            params.set_plain(id, plain);
        }
        assert_eq!(params.get_plain(60), Some(3.0));
        assert_eq!(params.get_plain(61), Some(8.0));
        assert_eq!(params.get_plain(62), Some(-0.25));
    }
}

const EDITABLE_ROUTE_COUNT: usize = 16;
type RoutePlains = [(f64, f64, f64); EDITABLE_ROUTE_COUNT];

fn pick_route_slot(plains: &RoutePlains, src: u16, dst: u16, overwrite_cursor: &mut u8) -> usize {
    if let Some((slot, _)) =
        plains
            .iter()
            .enumerate()
            .find(|(_, (route_src, route_dst, amount))| {
                amount.abs() >= 1.0e-6
                    && route_src.is_finite()
                    && route_dst.is_finite()
                    && route_src.round() == f64::from(src)
                    && route_dst.round() == f64::from(dst)
            })
    {
        return slot;
    }
    if let Some((slot, _)) = plains
        .iter()
        .enumerate()
        .find(|(_, (_, _, amount))| !amount.is_finite() || amount.abs() < 1.0e-6)
    {
        return slot;
    }
    let slot = usize::from(*overwrite_cursor % EDITABLE_ROUTE_COUNT as u8);
    *overwrite_cursor = (*overwrite_cursor + 1) % EDITABLE_ROUTE_COUNT as u8;
    slot
}

fn write_route_plains(slot: usize, src: u16, dst: u16, amount: f32) -> [(u32, f64); 3] {
    let first_id = 54 + u32::try_from(slot).unwrap_or(0) * 3;
    let amount = if amount.is_finite() {
        f64::from(amount.clamp(-1.0, 1.0))
    } else {
        0.0
    };
    if amount.abs() < 1.0e-6 {
        [(first_id, 0.0), (first_id + 1, 0.0), (first_id + 2, 0.0)]
    } else {
        [
            (first_id, f64::from(src)),
            (first_id + 1, f64::from(dst)),
            (first_id + 2, amount),
        ]
    }
}

slint::include_modules!();

const WINDOW_W: u32 = 1104;
const WINDOW_H: u32 = 688;

pub fn create_editor(params: Arc<HelmiraParams>) -> Option<Box<dyn Editor>> {
    let ui_zoom = UiZoom::new(WINDOW_W, WINDOW_H);
    let zoom_build = ui_zoom.clone();
    let scope_history = Arc::new(Mutex::new(Vec::<f32>::new()));
    let peak_display = Arc::new(Mutex::new((0.0f32, 0.0f32)));
    Some(Box::new(LxSlintEditor::new_with_zoom(
        params,
        ui_zoom,
        move |ctx| {
            let ui = AppWindow::new().expect("create Helmira window");
            ui.set_ui_zoom_percent(zoom_build.percent() as i32);
            // Seed Toggle/Cycle aliases from float defaults (<=> survives kit writes).
            ui.set_ui_filter_on(ui.get_filter_on() > 0.5);
            ui.set_ui_filter_tanh(ui.get_filter_tanh() > 0.5);
            ui.set_ui_formant_on(ui.get_formant_on() > 0.5);
            ui.set_ui_dist_on(ui.get_dist_on() > 0.5);
            ui.set_ui_delay_style(ui.get_delay_style() > 0.5);
            ui.set_ui_delay_on(ui.get_delay_on() > 0.5);
            ui.set_ui_reverb_on(ui.get_reverb_on() > 0.5);
            ui.set_ui_arp_on(ui.get_arp_on() > 0.5);
            ui.set_ui_arp_latch(ui.get_arp_latch() > 0.5);
            ui.set_ui_stutter_on(ui.get_stutter_on() > 0.5);
            ui.set_ui_osc1_harm(ui.get_osc1_harm() > 0.5);
            ui.set_ui_osc2_harm(ui.get_osc2_harm() > 0.5);
            #[allow(clippy::cast_possible_truncation)]
            {
                ui.set_ui_style(ui.get_style().round() as i32);
                ui.set_ui_shelf(ui.get_shelf().round() as i32);
                ui.set_ui_dist_type(ui.get_dist_type().round() as i32);
                ui.set_ui_sub_octave(ui.get_sub_octave().round() as i32);
                ui.set_ui_delay_sync(ui.get_delay_sync().round() as i32);
                ui.set_ui_arp_sync(ui.get_arp_sync().round() as i32);
                ui.set_ui_stutter_sync(ui.get_stutter_sync().round() as i32);
                ui.set_ui_step_sync(ui.get_step_sync().round() as i32);
                ui.set_ui_poly_lfo_sync(ui.get_poly_lfo_sync().round() as i32);
                ui.set_ui_mono_lfo1_sync(ui.get_mono_lfo1_sync().round() as i32);
                ui.set_ui_mono_lfo2_sync(ui.get_mono_lfo2_sync().round() as i32);
                ui.set_ui_stutter_resamp_sync(ui.get_stutter_resamp_sync().round() as i32);
                ui.set_ui_step_retrigger(ui.get_step_retrigger().round() as i32);
                ui.set_ui_step_play_mode(ui.get_step_play_mode().round() as i32);
                ui.set_ui_mono_lfo1_retrigger(ui.get_mono_lfo1_retrigger().round() as i32);
                ui.set_ui_mono_lfo2_retrigger(ui.get_mono_lfo2_retrigger().round() as i32);
                ui.set_ui_arp_pattern(ui.get_arp_pattern().round() as i32);
                ui.set_ui_smooth_rnd_sync(ui.get_smooth_rnd_sync().round() as i32);
            }
            let mut initial = preset::parse_native(
                include_bytes!("../presets/factory/Init.helmira"),
                &*ctx.params,
            )
            .expect("valid Init preset");
            initial.name = "Current Sound".into();
            initial.values = ctx
                .params
                .param_infos()
                .into_iter()
                .map(|info| (info.id, ctx.get_param_plain(info.id)))
                .collect();
            ui.set_preset_name(initial.name.clone().into());
            ui.set_preset_save_name(initial.name.clone().into());
            let current = Rc::new(RefCell::new(initial));
            let active_path = Rc::new(RefCell::new(None::<PathBuf>));
            let pending_import = Rc::new(RefCell::new(None::<preset::Preset>));
            let entries = Rc::new(RefCell::new(Vec::<PresetEntry>::new()));
            refresh_browser_ui(&ui, &ctx.params, &entries);
            {
                let weak = ui.as_weak();
                let entries = entries.clone();
                let params = Arc::clone(&ctx.params);
                ui.on_preset_refresh(move || {
                    if let Some(ui) = weak.upgrade() {
                        refresh_browser_ui(&ui, &params, &entries);
                    }
                });
            }
            {
                let weak = ui.as_weak();
                let entries = entries.clone();
                let current = current.clone();
                let active_path = active_path.clone();
                let ctx = ctx.clone();
                ui.on_preset_select(move |index| {
                    let Some(ui) = weak.upgrade() else {
                        return;
                    };
                    let Some(entry) = entries.borrow().get(index as usize).cloned() else {
                        return;
                    };
                    let bytes = match entry {
                        PresetEntry::Factory(key) => factory_text(key)
                            .map(|s| s.as_bytes().to_vec())
                            .ok_or("Factory-Preset fehlt".to_string())
                            .map(|bytes| (bytes, None)),
                        PresetEntry::User(path) => std::fs::read(&path)
                            .map_err(|e| e.to_string())
                            .map(|bytes| (bytes, Some(path))),
                    };
                    match bytes.and_then(|(b, path)| {
                        preset::parse_native(&b, &*ctx.params).map(|preset| (preset, path))
                    }) {
                        Ok((preset, path)) => {
                            install_preset(&ui, &ctx, &current, &active_path, preset, path)
                        }
                        Err(error) => show_preset_error(&ui, "Öffnen", &error),
                    }
                });
            }
            {
                let weak = ui.as_weak();
                let current = current.clone();
                let active_path = active_path.clone();
                let ctx = ctx.clone();
                ui.on_preset_open_file(move || {
                    let Some(path) = file_dialog::open_helmira() else {
                        return;
                    };
                    let Some(ui) = weak.upgrade() else {
                        return;
                    };
                    let result = std::fs::read(&path)
                        .map_err(|e| e.to_string())
                        .and_then(|bytes| preset::parse_native(&bytes, &*ctx.params));
                    match result {
                        Ok(preset) => {
                            install_preset(&ui, &ctx, &current, &active_path, preset, Some(path))
                        }
                        Err(error) => show_preset_error(&ui, "Öffnen", &error),
                    }
                });
            }
            {
                let weak = ui.as_weak();
                let pending_import = pending_import.clone();
                let ctx = ctx.clone();
                ui.on_preset_import_helm(move || {
                    let Some(path) = file_dialog::import_helm() else {
                        return;
                    };
                    let Some(ui) = weak.upgrade() else {
                        return;
                    };
                    let result = std::fs::read_to_string(path)
                        .map_err(|e| e.to_string())
                        .and_then(|text| preset::parse_helm(&text, &*ctx.params));
                    match result {
                        Ok(preset) => {
                            ui.set_preset_status(
                                format!("Helm-Import prüfen · {} Hinweise", preset.warnings.len())
                                    .into(),
                            );
                            ui.set_preset_report(preset.warnings.join("\n").into());
                            ui.set_preset_import_pending(true);
                            *pending_import.borrow_mut() = Some(preset);
                        }
                        Err(error) => show_preset_error(&ui, "Helm-Import", &error),
                    }
                });
            }
            {
                let weak = ui.as_weak();
                let current = current.clone();
                let active_path = active_path.clone();
                let pending_import = pending_import.clone();
                let ctx = ctx.clone();
                ui.on_preset_confirm_import(move || {
                    let Some(ui) = weak.upgrade() else {
                        return;
                    };
                    if let Some(preset) = pending_import.borrow_mut().take() {
                        install_preset(&ui, &ctx, &current, &active_path, preset, None);
                    }
                });
            }
            {
                let weak = ui.as_weak();
                let pending_import = pending_import.clone();
                ui.on_preset_cancel_import(move || {
                    pending_import.borrow_mut().take();
                    if let Some(ui) = weak.upgrade() {
                        ui.set_preset_import_pending(false);
                        ui.set_preset_status("Helm-Import abgebrochen".into());
                    }
                });
            }
            {
                let weak = ui.as_weak();
                let current = current.clone();
                let active_path = active_path.clone();
                let entries = entries.clone();
                let ctx = ctx.clone();
                ui.on_preset_save(move |name| {
                    let Some(ui) = weak.upgrade() else {
                        return;
                    };
                    let name = name.trim().to_string();
                    if !valid_preset_name(&name) {
                        show_preset_error(&ui, "Speichern", "Ungültiger Presetname");
                        return;
                    }
                    let result = user_preset_dir().and_then(|dir| {
                        std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
                        let preset = current_preset(&ctx, &current.borrow(), name.clone());
                        let bytes = preset::serialize_native(&preset)?;
                        let path = dir.join(format!("{name}.helmira"));
                        if path.exists() && active_path.borrow().as_ref() != Some(&path) {
                            return Err("Presetname bereits vergeben; anderes Ziel wählen".into());
                        }
                        std::fs::write(&path, bytes).map_err(|e| e.to_string())?;
                        Ok((preset, path))
                    });
                    match result {
                        Ok((preset, path)) => {
                            show_preset(&ui, &preset);
                            *current.borrow_mut() = preset;
                            *active_path.borrow_mut() = Some(path);
                            refresh_browser_ui(&ui, &ctx.params, &entries);
                        }
                        Err(error) => show_preset_error(&ui, "Speichern", &error),
                    }
                });
            }
            {
                let weak = ui.as_weak();
                let current = current.clone();
                let ctx = ctx.clone();
                ui.on_preset_export(move || {
                    let Some(path) = file_dialog::export_helmira() else {
                        return;
                    };
                    let Some(ui) = weak.upgrade() else {
                        return;
                    };
                    let name = ui.get_preset_save_name().trim().to_string();
                    let name = if name.is_empty() {
                        current.borrow().name.clone()
                    } else {
                        name
                    };
                    let preset = current_preset(&ctx, &current.borrow(), name);
                    let result = preset::serialize_native(&preset)
                        .and_then(|bytes| std::fs::write(path, bytes).map_err(|e| e.to_string()));
                    match result {
                        Ok(()) => {
                            ui.set_preset_status("Preset exportiert".into());
                            ui.set_preset_report("Preset exportiert".into());
                        }
                        Err(error) => show_preset_error(&ui, "Export", &error),
                    }
                });
            }
            {
                let z = zoom_build.clone();
                let s = ctx.clone();
                ui.on_ui_zoom_changed(move |p| {
                    apply_ui_zoom(&z, |w, h| s.request_resize(w, h), p as u32);
                });
            }
            macro_rules! bind {
                ($callback:ident, $id:literal) => {
                    ui.$callback(automation_handler(ctx.clone(), $id));
                };
            }
            bind!(on_master_changed, 1);
            bind!(on_mono_floor_changed, 189);
            bind!(on_osc1_vol_changed, 6);
            bind!(on_osc1_transpose_changed, 7);
            bind!(on_osc1_tune_changed, 8);
            bind!(on_osc1_wave_changed, 9);
            bind!(on_osc2_vol_changed, 10);
            bind!(on_osc2_transpose_changed, 11);
            bind!(on_osc2_tune_changed, 12);
            bind!(on_osc2_wave_changed, 13);
            bind!(on_sub_vol_changed, 14);
            bind!(on_sub_wave_changed, 15);
            bind!(on_sub_octave_changed, 16);
            bind!(on_sub_shuffle_changed, 185);
            bind!(on_noise_vol_changed, 17);
            bind!(on_noise_color_changed, 190);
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
            bind!(on_filter_tanh_changed, 186);
            bind!(on_osc1_supersaw_mix_changed, 187);
            bind!(on_osc2_supersaw_mix_changed, 188);
            bind!(on_style_changed, 148);
            bind!(on_shelf_changed, 149);
            bind!(on_osc1_spread_changed, 175);
            bind!(on_osc2_spread_changed, 176);
            bind!(on_step_num_changed, 104);
            bind!(on_step_rate_changed, 105);
            bind!(on_step_sync_changed, 106);
            bind!(on_step_tempo_changed, 107);
            bind!(on_step_retrigger_changed, 108);
            bind!(on_step_smooth_changed, 109);
            bind!(on_step_play_mode_changed, 191);
            bind!(on_step_01_changed, 110);
            bind!(on_step_02_changed, 111);
            bind!(on_step_03_changed, 112);
            bind!(on_step_04_changed, 113);
            bind!(on_step_05_changed, 114);
            bind!(on_step_06_changed, 115);
            bind!(on_step_07_changed, 116);
            bind!(on_step_08_changed, 117);
            bind!(on_step_09_changed, 118);
            bind!(on_step_10_changed, 119);
            bind!(on_step_11_changed, 120);
            bind!(on_step_12_changed, 121);
            bind!(on_step_13_changed, 122);
            bind!(on_step_14_changed, 123);
            bind!(on_step_15_changed, 124);
            bind!(on_step_16_changed, 125);
            bind!(on_step_17_changed, 126);
            bind!(on_step_18_changed, 127);
            bind!(on_step_19_changed, 128);
            bind!(on_step_20_changed, 129);
            bind!(on_step_21_changed, 130);
            bind!(on_step_22_changed, 131);
            bind!(on_step_23_changed, 132);
            bind!(on_step_24_changed, 133);
            bind!(on_step_25_changed, 134);
            bind!(on_step_26_changed, 135);
            bind!(on_step_27_changed, 136);
            bind!(on_step_28_changed, 137);
            bind!(on_step_29_changed, 138);
            bind!(on_step_30_changed, 139);
            bind!(on_step_31_changed, 140);
            bind!(on_step_32_changed, 141);
            bind!(on_stutter_on_changed, 150);
            bind!(on_stutter_freq_changed, 151);
            bind!(on_stutter_sync_changed, 152);
            bind!(on_stutter_tempo_changed, 153);
            bind!(on_stutter_resamp_freq_changed, 154);
            bind!(on_stutter_resamp_sync_changed, 155);
            bind!(on_stutter_resamp_tempo_changed, 156);
            bind!(on_stutter_soft_changed, 157);
            bind!(on_formant_on_changed, 158);
            bind!(on_formant_x_changed, 159);
            bind!(on_formant_y_changed, 160);
            bind!(on_dist_on_changed, 161);
            bind!(on_dist_type_changed, 162);
            bind!(on_dist_drive_changed, 163);
            bind!(on_dist_mix_changed, 164);
            bind!(on_delay_on_changed, 165);
            bind!(on_delay_fb_changed, 166);
            bind!(on_delay_mix_changed, 167);
            bind!(on_delay_freq_changed, 168);
            bind!(on_delay_sync_changed, 169);
            bind!(on_delay_tempo_changed, 170);
            bind!(on_delay_spread_changed, 196);
            bind!(on_delay_damp_changed, 197);
            bind!(on_delay_style_changed, 198);
            bind!(on_reverb_on_changed, 171);
            bind!(on_reverb_damp_changed, 172);
            bind!(on_reverb_mix_changed, 173);
            bind!(on_reverb_fb_changed, 174);
            bind!(on_reverb_pre_delay_changed, 199);
            bind!(on_reverb_size_changed, 200);
            bind!(on_velocity_track_changed, 177);
            bind!(on_polyphony_changed, 201);
            bind!(on_pitch_bend_range_changed, 202);
            bind!(on_portamento_changed, 203);
            bind!(on_portamento_type_changed, 204);
            bind!(on_legato_changed, 205);
            bind!(on_arp_on_changed, 178);
            bind!(on_arp_freq_changed, 179);
            bind!(on_arp_sync_changed, 180);
            bind!(on_arp_tempo_changed, 181);
            bind!(on_arp_gate_changed, 182);
            bind!(on_arp_octaves_changed, 183);
            bind!(on_arp_pattern_changed, 184);
            bind!(on_arp_latch_changed, 192);
            bind!(on_mod_a_changed, 28);
            bind!(on_mod_d_changed, 29);
            bind!(on_mod_s_changed, 30);
            bind!(on_mod_r_changed, 31);
            bind!(on_poly_lfo_amp_changed, 37);
            bind!(on_poly_lfo_freq_changed, 38);
            bind!(on_poly_lfo_wave_changed, 39);
            bind!(on_poly_lfo_sync_changed, 40);
            bind!(on_poly_lfo_tempo_changed, 41);
            bind!(on_mono_lfo1_amp_changed, 42);
            bind!(on_mono_lfo1_freq_changed, 43);
            bind!(on_mono_lfo1_wave_changed, 44);
            bind!(on_mono_lfo1_sync_changed, 45);
            bind!(on_mono_lfo1_tempo_changed, 46);
            bind!(on_mono_lfo1_retrigger_changed, 47);
            bind!(on_mono_lfo2_amp_changed, 48);
            bind!(on_mono_lfo2_freq_changed, 49);
            bind!(on_mono_lfo2_wave_changed, 50);
            bind!(on_mono_lfo2_sync_changed, 51);
            bind!(on_mono_lfo2_tempo_changed, 52);
            bind!(on_mono_lfo2_retrigger_changed, 53);
            bind!(on_smooth_rnd_amp_changed, 102);
            bind!(on_smooth_rnd_smooth_changed, 103);
            bind!(on_smooth_rnd_rate_changed, 193);
            bind!(on_smooth_rnd_sync_changed, 194);
            bind!(on_smooth_rnd_tempo_changed, 195);
            bind!(on_route_01_src_changed, 54);
            bind!(on_route_01_dst_changed, 55);
            bind!(on_route_01_amt_changed, 56);
            bind!(on_route_02_src_changed, 57);
            bind!(on_route_02_dst_changed, 58);
            bind!(on_route_02_amt_changed, 59);
            bind!(on_route_03_src_changed, 60);
            bind!(on_route_03_dst_changed, 61);
            bind!(on_route_03_amt_changed, 62);
            bind!(on_route_04_src_changed, 63);
            bind!(on_route_04_dst_changed, 64);
            bind!(on_route_04_amt_changed, 65);
            bind!(on_route_05_src_changed, 66);
            bind!(on_route_05_dst_changed, 67);
            bind!(on_route_05_amt_changed, 68);
            bind!(on_route_06_src_changed, 69);
            bind!(on_route_06_dst_changed, 70);
            bind!(on_route_06_amt_changed, 71);
            bind!(on_route_07_src_changed, 72);
            bind!(on_route_07_dst_changed, 73);
            bind!(on_route_07_amt_changed, 74);
            bind!(on_route_08_src_changed, 75);
            bind!(on_route_08_dst_changed, 76);
            bind!(on_route_08_amt_changed, 77);
            bind!(on_route_09_src_changed, 78);
            bind!(on_route_09_dst_changed, 79);
            bind!(on_route_09_amt_changed, 80);
            bind!(on_route_10_src_changed, 81);
            bind!(on_route_10_dst_changed, 82);
            bind!(on_route_10_amt_changed, 83);
            bind!(on_route_11_src_changed, 84);
            bind!(on_route_11_dst_changed, 85);
            bind!(on_route_11_amt_changed, 86);
            bind!(on_route_12_src_changed, 87);
            bind!(on_route_12_dst_changed, 88);
            bind!(on_route_12_amt_changed, 89);
            bind!(on_route_13_src_changed, 90);
            bind!(on_route_13_dst_changed, 91);
            bind!(on_route_13_amt_changed, 92);
            bind!(on_route_14_src_changed, 93);
            bind!(on_route_14_dst_changed, 94);
            bind!(on_route_14_amt_changed, 95);
            bind!(on_route_15_src_changed, 96);
            bind!(on_route_15_dst_changed, 97);
            bind!(on_route_15_amt_changed, 98);
            bind!(on_route_16_src_changed, 99);
            bind!(on_route_16_dst_changed, 100);
            bind!(on_route_16_amt_changed, 101);
            let overwrite_cursor = Rc::new(Cell::new(0u8));
            let route_ctx = ctx.clone();
            let route_cursor = overwrite_cursor.clone();
            ui.on_mod_amount_changed(move |src, dst, amount| {
                apply_mod_amount(&route_ctx, &route_cursor, src, dst, amount);
            });
            ui.on_mod_source_clicked(|_| {});
            ui
        },
        move |ui, ctx| {
            macro_rules! sync {
                ($get:ident, $set:ident, $id:literal) => {
                    sync_plain(ui.$get(), ctx, $id, |value| ui.$set(value));
                };
            }
            sync!(get_master, set_master, 1);
            sync!(get_mono_floor, set_mono_floor, 189);
            sync!(get_osc1_vol, set_osc1_vol, 6);
            sync!(get_osc1_transpose, set_osc1_transpose, 7);
            sync!(get_osc1_tune, set_osc1_tune, 8);
            sync!(get_osc1_wave, set_osc1_wave, 9);
            sync!(get_osc2_vol, set_osc2_vol, 10);
            sync!(get_osc2_transpose, set_osc2_transpose, 11);
            sync!(get_osc2_tune, set_osc2_tune, 12);
            sync!(get_osc2_wave, set_osc2_wave, 13);
            sync!(get_sub_vol, set_sub_vol, 14);
            sync!(get_sub_wave, set_sub_wave, 15);
            sync!(get_sub_octave, set_sub_octave, 16);
            {
                #[allow(clippy::cast_possible_truncation)]
                let value = ctx.get_param_plain(16u32) as f32;
                if value.is_finite() {
                    ui.set_ui_sub_octave(value.round() as i32);
                }
            }
            sync!(get_sub_shuffle, set_sub_shuffle, 185);
            sync!(get_noise_vol, set_noise_vol, 17);
            sync!(get_noise_color, set_noise_color, 190);
            sync!(get_cross_mod, set_cross_mod, 18);
            sync!(get_feedback_amt, set_feedback_amt, 19);
            sync!(get_feedback_transpose, set_feedback_transpose, 20);
            sync!(get_feedback_tune, set_feedback_tune, 21);
            sync!(get_osc1_uni_voices, set_osc1_uni_voices, 22);
            sync!(get_osc1_uni_detune, set_osc1_uni_detune, 23);
            sync!(get_osc1_harm, set_osc1_harm, 24);
            {
                #[allow(clippy::cast_possible_truncation)]
                let value = ctx.get_param_plain(24u32) as f32;
                if value.is_finite() {
                    ui.set_ui_osc1_harm(value > 0.5);
                }
            }
            sync!(get_osc2_uni_voices, set_osc2_uni_voices, 25);
            sync!(get_osc2_uni_detune, set_osc2_uni_detune, 26);
            sync!(get_osc2_harm, set_osc2_harm, 27);
            {
                #[allow(clippy::cast_possible_truncation)]
                let value = ctx.get_param_plain(27u32) as f32;
                if value.is_finite() {
                    ui.set_ui_osc2_harm(value > 0.5);
                }
            }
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
            {
                #[allow(clippy::cast_possible_truncation)]
                let value = ctx.get_param_plain(142u32) as f32;
                if value.is_finite() {
                    ui.set_ui_filter_on(value > 0.5);
                }
            }
            sync!(get_cutoff, set_cutoff, 143);
            sync!(get_resonance, set_resonance, 144);
            sync!(get_keytrack, set_keytrack, 145);
            sync!(get_blend, set_blend, 146);
            sync!(get_drive, set_drive, 147);
            sync!(get_filter_tanh, set_filter_tanh, 186);
            sync!(get_osc1_supersaw_mix, set_osc1_supersaw_mix, 187);
            sync!(get_osc2_supersaw_mix, set_osc2_supersaw_mix, 188);
            {
                let value = ctx.get_param_plain(186u32);
                if value.is_finite() {
                    ui.set_ui_filter_tanh(value > 0.5);
                }
            }
            sync!(get_style, set_style, 148);
            {
                #[allow(clippy::cast_possible_truncation)]
                let value = ctx.get_param_plain(148u32) as f32;
                if value.is_finite() {
                    ui.set_ui_style(value.round() as i32);
                }
            }
            sync!(get_shelf, set_shelf, 149);
            {
                #[allow(clippy::cast_possible_truncation)]
                let value = ctx.get_param_plain(149u32) as f32;
                if value.is_finite() {
                    ui.set_ui_shelf(value.round() as i32);
                }
            }
            sync!(get_osc1_spread, set_osc1_spread, 175);
            sync!(get_osc2_spread, set_osc2_spread, 176);
            sync!(get_step_num, set_step_num, 104);
            sync!(get_step_rate, set_step_rate, 105);
            sync!(get_step_sync, set_step_sync, 106);
            {
                #[allow(clippy::cast_possible_truncation)]
                let value = ctx.get_param_plain(106u32) as f32;
                if value.is_finite() {
                    ui.set_ui_step_sync(value.round() as i32);
                }
            }
            sync!(get_step_tempo, set_step_tempo, 107);
            sync!(get_step_retrigger, set_step_retrigger, 108);
            {
                #[allow(clippy::cast_possible_truncation)]
                let value = ctx.get_param_plain(108u32) as f32;
                if value.is_finite() {
                    ui.set_ui_step_retrigger(value.round() as i32);
                }
            }
            sync!(get_step_smooth, set_step_smooth, 109);
            sync!(get_step_play_mode, set_step_play_mode, 191);
            {
                #[allow(clippy::cast_possible_truncation)]
                let value = ctx.get_param_plain(191u32) as f32;
                if value.is_finite() {
                    ui.set_ui_step_play_mode(value.round() as i32);
                }
            }
            sync!(get_step_01, set_step_01, 110);
            sync!(get_step_02, set_step_02, 111);
            sync!(get_step_03, set_step_03, 112);
            sync!(get_step_04, set_step_04, 113);
            sync!(get_step_05, set_step_05, 114);
            sync!(get_step_06, set_step_06, 115);
            sync!(get_step_07, set_step_07, 116);
            sync!(get_step_08, set_step_08, 117);
            sync!(get_step_09, set_step_09, 118);
            sync!(get_step_10, set_step_10, 119);
            sync!(get_step_11, set_step_11, 120);
            sync!(get_step_12, set_step_12, 121);
            sync!(get_step_13, set_step_13, 122);
            sync!(get_step_14, set_step_14, 123);
            sync!(get_step_15, set_step_15, 124);
            sync!(get_step_16, set_step_16, 125);
            sync!(get_step_17, set_step_17, 126);
            sync!(get_step_18, set_step_18, 127);
            sync!(get_step_19, set_step_19, 128);
            sync!(get_step_20, set_step_20, 129);
            sync!(get_step_21, set_step_21, 130);
            sync!(get_step_22, set_step_22, 131);
            sync!(get_step_23, set_step_23, 132);
            sync!(get_step_24, set_step_24, 133);
            sync!(get_step_25, set_step_25, 134);
            sync!(get_step_26, set_step_26, 135);
            sync!(get_step_27, set_step_27, 136);
            sync!(get_step_28, set_step_28, 137);
            sync!(get_step_29, set_step_29, 138);
            sync!(get_step_30, set_step_30, 139);
            sync!(get_step_31, set_step_31, 140);
            sync!(get_step_32, set_step_32, 141);
            sync!(get_stutter_on, set_stutter_on, 150);
            {
                #[allow(clippy::cast_possible_truncation)]
                let value = ctx.get_param_plain(150u32) as f32;
                if value.is_finite() {
                    ui.set_ui_stutter_on(value > 0.5);
                }
            }
            sync!(get_stutter_freq, set_stutter_freq, 151);
            sync!(get_stutter_sync, set_stutter_sync, 152);
            {
                #[allow(clippy::cast_possible_truncation)]
                let value = ctx.get_param_plain(152u32) as f32;
                if value.is_finite() {
                    ui.set_ui_stutter_sync(value.round() as i32);
                }
            }
            sync!(get_stutter_tempo, set_stutter_tempo, 153);
            sync!(get_stutter_resamp_freq, set_stutter_resamp_freq, 154);
            sync!(get_stutter_resamp_sync, set_stutter_resamp_sync, 155);
            {
                #[allow(clippy::cast_possible_truncation)]
                let value = ctx.get_param_plain(155u32) as f32;
                if value.is_finite() {
                    ui.set_ui_stutter_resamp_sync(value.round() as i32);
                }
            }
            sync!(get_stutter_resamp_tempo, set_stutter_resamp_tempo, 156);
            sync!(get_stutter_soft, set_stutter_soft, 157);
            sync!(get_formant_on, set_formant_on, 158);
            {
                #[allow(clippy::cast_possible_truncation)]
                let value = ctx.get_param_plain(158u32) as f32;
                if value.is_finite() {
                    ui.set_ui_formant_on(value > 0.5);
                }
            }
            sync!(get_formant_x, set_formant_x, 159);
            sync!(get_formant_y, set_formant_y, 160);
            sync!(get_dist_on, set_dist_on, 161);
            {
                #[allow(clippy::cast_possible_truncation)]
                let value = ctx.get_param_plain(161u32) as f32;
                if value.is_finite() {
                    ui.set_ui_dist_on(value > 0.5);
                }
            }
            sync!(get_dist_type, set_dist_type, 162);
            {
                #[allow(clippy::cast_possible_truncation)]
                let value = ctx.get_param_plain(162u32) as f32;
                if value.is_finite() {
                    ui.set_ui_dist_type(value.round() as i32);
                }
            }
            sync!(get_dist_drive, set_dist_drive, 163);
            sync!(get_dist_mix, set_dist_mix, 164);
            sync!(get_delay_on, set_delay_on, 165);
            {
                #[allow(clippy::cast_possible_truncation)]
                let value = ctx.get_param_plain(165u32) as f32;
                if value.is_finite() {
                    ui.set_ui_delay_on(value > 0.5);
                }
            }
            sync!(get_delay_fb, set_delay_fb, 166);
            sync!(get_delay_mix, set_delay_mix, 167);
            sync!(get_delay_freq, set_delay_freq, 168);
            sync!(get_delay_sync, set_delay_sync, 169);
            {
                #[allow(clippy::cast_possible_truncation)]
                let value = ctx.get_param_plain(169u32) as f32;
                if value.is_finite() {
                    ui.set_ui_delay_sync(value.round() as i32);
                }
            }
            sync!(get_delay_tempo, set_delay_tempo, 170);
            sync!(get_delay_spread, set_delay_spread, 196);
            sync!(get_delay_damp, set_delay_damp, 197);
            sync!(get_delay_style, set_delay_style, 198);
            {
                #[allow(clippy::cast_possible_truncation)]
                let value = ctx.get_param_plain(198u32) as f32;
                if value.is_finite() {
                    ui.set_ui_delay_style(value > 0.5);
                }
            }
            sync!(get_reverb_on, set_reverb_on, 171);
            {
                #[allow(clippy::cast_possible_truncation)]
                let value = ctx.get_param_plain(171u32) as f32;
                if value.is_finite() {
                    ui.set_ui_reverb_on(value > 0.5);
                }
            }
            sync!(get_reverb_damp, set_reverb_damp, 172);
            sync!(get_reverb_mix, set_reverb_mix, 173);
            sync!(get_reverb_fb, set_reverb_fb, 174);
            sync!(get_reverb_pre_delay, set_reverb_pre_delay, 199);
            sync!(get_reverb_size, set_reverb_size, 200);
            sync!(get_velocity_track, set_velocity_track, 177);
            sync!(get_polyphony, set_polyphony, 201);
            sync!(get_pitch_bend_range, set_pitch_bend_range, 202);
            sync!(get_portamento, set_portamento, 203);
            sync!(get_portamento_type, set_portamento_type, 204);
            sync!(get_legato, set_legato, 205);
            sync!(get_arp_on, set_arp_on, 178);
            {
                #[allow(clippy::cast_possible_truncation)]
                let value = ctx.get_param_plain(178u32) as f32;
                if value.is_finite() {
                    ui.set_ui_arp_on(value > 0.5);
                }
            }
            sync!(get_arp_freq, set_arp_freq, 179);
            sync!(get_arp_sync, set_arp_sync, 180);
            {
                #[allow(clippy::cast_possible_truncation)]
                let value = ctx.get_param_plain(180u32) as f32;
                if value.is_finite() {
                    ui.set_ui_arp_sync(value.round() as i32);
                }
            }
            sync!(get_arp_tempo, set_arp_tempo, 181);
            sync!(get_arp_gate, set_arp_gate, 182);
            sync!(get_arp_octaves, set_arp_octaves, 183);
            sync!(get_arp_pattern, set_arp_pattern, 184);
            {
                #[allow(clippy::cast_possible_truncation)]
                let value = ctx.get_param_plain(184u32) as f32;
                if value.is_finite() {
                    ui.set_ui_arp_pattern(value.round() as i32);
                }
            }
            sync!(get_arp_latch, set_arp_latch, 192);
            {
                #[allow(clippy::cast_possible_truncation)]
                let value = ctx.get_param_plain(192u32) as f32;
                if value.is_finite() {
                    ui.set_ui_arp_latch(value > 0.5);
                }
            }
            sync!(get_mod_a, set_mod_a, 28);
            sync!(get_mod_d, set_mod_d, 29);
            sync!(get_mod_s, set_mod_s, 30);
            sync!(get_mod_r, set_mod_r, 31);
            sync!(get_poly_lfo_amp, set_poly_lfo_amp, 37);
            sync!(get_poly_lfo_freq, set_poly_lfo_freq, 38);
            sync!(get_poly_lfo_wave, set_poly_lfo_wave, 39);
            sync!(get_poly_lfo_sync, set_poly_lfo_sync, 40);
            {
                #[allow(clippy::cast_possible_truncation)]
                let value = ctx.get_param_plain(40u32) as f32;
                if value.is_finite() {
                    ui.set_ui_poly_lfo_sync(value.round() as i32);
                }
            }
            sync!(get_poly_lfo_tempo, set_poly_lfo_tempo, 41);
            sync!(get_mono_lfo1_amp, set_mono_lfo1_amp, 42);
            sync!(get_mono_lfo1_freq, set_mono_lfo1_freq, 43);
            sync!(get_mono_lfo1_wave, set_mono_lfo1_wave, 44);
            sync!(get_mono_lfo1_sync, set_mono_lfo1_sync, 45);
            {
                #[allow(clippy::cast_possible_truncation)]
                let value = ctx.get_param_plain(45u32) as f32;
                if value.is_finite() {
                    ui.set_ui_mono_lfo1_sync(value.round() as i32);
                }
            }
            sync!(get_mono_lfo1_tempo, set_mono_lfo1_tempo, 46);
            sync!(get_mono_lfo1_retrigger, set_mono_lfo1_retrigger, 47);
            {
                #[allow(clippy::cast_possible_truncation)]
                let value = ctx.get_param_plain(47u32) as f32;
                if value.is_finite() {
                    ui.set_ui_mono_lfo1_retrigger(value.round() as i32);
                }
            }
            sync!(get_mono_lfo2_amp, set_mono_lfo2_amp, 48);
            sync!(get_mono_lfo2_freq, set_mono_lfo2_freq, 49);
            sync!(get_mono_lfo2_wave, set_mono_lfo2_wave, 50);
            sync!(get_mono_lfo2_sync, set_mono_lfo2_sync, 51);
            {
                #[allow(clippy::cast_possible_truncation)]
                let value = ctx.get_param_plain(51u32) as f32;
                if value.is_finite() {
                    ui.set_ui_mono_lfo2_sync(value.round() as i32);
                }
            }
            sync!(get_mono_lfo2_tempo, set_mono_lfo2_tempo, 52);
            sync!(get_mono_lfo2_retrigger, set_mono_lfo2_retrigger, 53);
            {
                #[allow(clippy::cast_possible_truncation)]
                let value = ctx.get_param_plain(53u32) as f32;
                if value.is_finite() {
                    ui.set_ui_mono_lfo2_retrigger(value.round() as i32);
                }
            }
            sync!(get_smooth_rnd_amp, set_smooth_rnd_amp, 102);
            sync!(get_smooth_rnd_smooth, set_smooth_rnd_smooth, 103);
            sync!(get_smooth_rnd_rate, set_smooth_rnd_rate, 193);
            sync!(get_smooth_rnd_sync, set_smooth_rnd_sync, 194);
            {
                #[allow(clippy::cast_possible_truncation)]
                let value = ctx.get_param_plain(194u32) as f32;
                if value.is_finite() {
                    ui.set_ui_smooth_rnd_sync(value.round() as i32);
                }
            }
            sync!(get_smooth_rnd_tempo, set_smooth_rnd_tempo, 195);
            sync!(get_route_01_src, set_route_01_src, 54);
            sync!(get_route_01_dst, set_route_01_dst, 55);
            sync!(get_route_01_amt, set_route_01_amt, 56);
            sync!(get_route_02_src, set_route_02_src, 57);
            sync!(get_route_02_dst, set_route_02_dst, 58);
            sync!(get_route_02_amt, set_route_02_amt, 59);
            sync!(get_route_03_src, set_route_03_src, 60);
            sync!(get_route_03_dst, set_route_03_dst, 61);
            sync!(get_route_03_amt, set_route_03_amt, 62);
            sync!(get_route_04_src, set_route_04_src, 63);
            sync!(get_route_04_dst, set_route_04_dst, 64);
            sync!(get_route_04_amt, set_route_04_amt, 65);
            sync!(get_route_05_src, set_route_05_src, 66);
            sync!(get_route_05_dst, set_route_05_dst, 67);
            sync!(get_route_05_amt, set_route_05_amt, 68);
            sync!(get_route_06_src, set_route_06_src, 69);
            sync!(get_route_06_dst, set_route_06_dst, 70);
            sync!(get_route_06_amt, set_route_06_amt, 71);
            sync!(get_route_07_src, set_route_07_src, 72);
            sync!(get_route_07_dst, set_route_07_dst, 73);
            sync!(get_route_07_amt, set_route_07_amt, 74);
            sync!(get_route_08_src, set_route_08_src, 75);
            sync!(get_route_08_dst, set_route_08_dst, 76);
            sync!(get_route_08_amt, set_route_08_amt, 77);
            sync!(get_route_09_src, set_route_09_src, 78);
            sync!(get_route_09_dst, set_route_09_dst, 79);
            sync!(get_route_09_amt, set_route_09_amt, 80);
            sync!(get_route_10_src, set_route_10_src, 81);
            sync!(get_route_10_dst, set_route_10_dst, 82);
            sync!(get_route_10_amt, set_route_10_amt, 83);
            sync!(get_route_11_src, set_route_11_src, 84);
            sync!(get_route_11_dst, set_route_11_dst, 85);
            sync!(get_route_11_amt, set_route_11_amt, 86);
            sync!(get_route_12_src, set_route_12_src, 87);
            sync!(get_route_12_dst, set_route_12_dst, 88);
            sync!(get_route_12_amt, set_route_12_amt, 89);
            sync!(get_route_13_src, set_route_13_src, 90);
            sync!(get_route_13_dst, set_route_13_dst, 91);
            sync!(get_route_13_amt, set_route_13_amt, 92);
            sync!(get_route_14_src, set_route_14_src, 93);
            sync!(get_route_14_dst, set_route_14_dst, 94);
            sync!(get_route_14_amt, set_route_14_amt, 95);
            sync!(get_route_15_src, set_route_15_src, 96);
            sync!(get_route_15_dst, set_route_15_dst, 97);
            sync!(get_route_15_amt, set_route_15_amt, 98);
            sync!(get_route_16_src, set_route_16_src, 99);
            sync!(get_route_16_dst, set_route_16_dst, 100);
            sync!(get_route_16_amt, set_route_16_amt, 101);
            let fresh = ctx.params.output_tap.drain();
            if !fresh.is_empty() {
                let mut history = scope_history
                    .lock()
                    .unwrap_or_else(|error| error.into_inner());
                history.extend(fresh);
                if history.len() > 128 {
                    let excess = history.len() - 128;
                    history.drain(..excess);
                }
                ui.set_output_trace(scope_path(&history).into());
            }
            let left = f32::from_bits(ctx.params.output_peak_l.swap(0, Ordering::Relaxed));
            let right = f32::from_bits(ctx.params.output_peak_r.swap(0, Ordering::Relaxed));
            let mut display = peak_display
                .lock()
                .unwrap_or_else(|error| error.into_inner());
            display.0 = left.max(display.0 * 0.88).clamp(0.0, 1.0);
            display.1 = right.max(display.1 * 0.88).clamp(0.0, 1.0);
            ui.set_output_peak_l(display.0);
            ui.set_output_peak_r(display.1);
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

fn apply_mod_amount(
    ctx: &LxPluginContext<HelmiraParams>,
    overwrite_cursor: &Cell<u8>,
    src: i32,
    dst: i32,
    amount: f32,
) {
    if !(0..=13).contains(&src) || !(0..=85).contains(&dst) {
        return;
    }
    let plains = std::array::from_fn(|slot| {
        let first_id = 54 + u32::try_from(slot).unwrap_or(0) * 3;
        (
            ctx.get_param_plain(first_id),
            ctx.get_param_plain(first_id + 1),
            ctx.get_param_plain(first_id + 2),
        )
    });
    let mut next_overwrite = overwrite_cursor.get();
    let slot = pick_route_slot(&plains, src as u16, dst as u16, &mut next_overwrite);
    overwrite_cursor.set(next_overwrite);
    let updates = write_route_plains(slot, src as u16, dst as u16, amount);
    let infos = ctx.params.param_infos();
    for &(id, plain) in &updates {
        if let Some(info) = infos.iter().find(|info| info.id == id) {
            ctx.automate(id, info.range.normalize(plain));
        }
    }
    ctx.params.snap_smoothers();
}

fn sync_plain(current: f32, ctx: &LxPluginContext<HelmiraParams>, id: u32, set: impl FnOnce(f32)) {
    #[allow(clippy::cast_possible_truncation)]
    let value = ctx.get_param_plain(id) as f32;
    if value.is_finite() && (value - current).abs() > 1.0e-4 {
        set(value);
    }
}

#[derive(Clone)]
enum PresetEntry {
    Factory(&'static str),
    User(PathBuf),
}

fn refresh_browser_ui(
    ui: &AppWindow,
    params: &HelmiraParams,
    entries: &Rc<RefCell<Vec<PresetEntry>>>,
) {
    let (new_entries, labels) = browser_entries(params);
    *entries.borrow_mut() = new_entries;
    ui.set_preset_items(slint::ModelRc::new(slint::VecModel::from(labels)));
}

fn install_preset(
    ui: &AppWindow,
    ctx: &LxPluginContext<HelmiraParams>,
    current: &Rc<RefCell<preset::Preset>>,
    active_path: &Rc<RefCell<Option<PathBuf>>>,
    preset: preset::Preset,
    path: Option<PathBuf>,
) {
    apply_preset(ctx, &preset);
    show_preset(ui, &preset);
    ui.set_preset_import_pending(false);
    *current.borrow_mut() = preset;
    *active_path.borrow_mut() = path;
}

fn factory_text(key: &str) -> Option<&'static str> {
    match key {
        "Init" => Some(include_str!("../presets/factory/Init.helmira")),
        "Basic Saw" => Some(include_str!("../presets/factory/Basic Saw.helmira")),
        _ => None,
    }
}

fn user_preset_dir() -> Result<PathBuf, String> {
    #[cfg(windows)]
    let base = std::env::var_os("APPDATA")
        .map(PathBuf::from)
        .ok_or("APPDATA fehlt")?;
    #[cfg(not(windows))]
    let base = std::env::var_os("HOME")
        .map(PathBuf::from)
        .ok_or("HOME fehlt")?
        .join(".local/share");
    Ok(base.join("LX Audiolabs").join("Helmira").join("Presets"))
}

fn browser_entries(params: &HelmiraParams) -> (Vec<PresetEntry>, Vec<slint::SharedString>) {
    let mut entries = vec![
        PresetEntry::Factory("Init"),
        PresetEntry::Factory("Basic Saw"),
    ];
    let mut labels: Vec<slint::SharedString> =
        vec!["Factory · Init".into(), "Factory · Basic Saw".into()];
    if let Ok(dir) = user_preset_dir()
        && let Ok(files) = std::fs::read_dir(dir)
    {
        let mut paths: Vec<_> = files
            .filter_map(Result::ok)
            .map(|entry| entry.path())
            .filter(|path| {
                path.extension()
                    .is_some_and(|ext| ext.eq_ignore_ascii_case("helmira"))
            })
            .collect();
        paths.sort();
        for path in paths {
            let name = std::fs::read(&path)
                .ok()
                .and_then(|bytes| preset::parse_native(&bytes, params).ok())
                .map(|p| p.name)
                .unwrap_or_else(|| {
                    path.file_stem()
                        .unwrap_or_default()
                        .to_string_lossy()
                        .into_owned()
                });
            labels.push(format!("User · {name}").into());
            entries.push(PresetEntry::User(path));
        }
    }
    (entries, labels)
}

fn show_preset(ui: &AppWindow, preset: &preset::Preset) {
    ui.set_preset_name(preset.name.clone().into());
    ui.set_preset_save_name(preset.name.clone().into());
    ui.set_preset_status(format!("{} · {} Warnungen", preset.name, preset.warnings.len()).into());
    ui.set_preset_report(if preset.warnings.is_empty() {
        format!("{} · {}", preset.name, preset.author).into()
    } else {
        preset.warnings.join("\n").into()
    });
}

fn show_preset_error(ui: &AppWindow, action: &str, error: &str) {
    ui.set_preset_status(format!("{action} fehlgeschlagen").into());
    ui.set_preset_report(format!("{action}: {error}").into());
}

fn apply_preset(ctx: &LxPluginContext<HelmiraParams>, preset: &preset::Preset) {
    // Host bridge gets begin/set/end per id so automation + UI see the load.
    // No bulk gesture API yet; per-id is the honest CLAP path.
    let infos = ctx.params.param_infos();
    for (&id, &plain) in &preset.values {
        let Some(info) = infos.iter().find(|info| info.id == id) else {
            continue;
        };
        ctx.automate(id, info.range.normalize(plain));
    }
    ctx.params.snap_smoothers();
}

fn current_preset(
    ctx: &LxPluginContext<HelmiraParams>,
    template: &preset::Preset,
    name: String,
) -> preset::Preset {
    let mut result = template.clone();
    result.name = name;
    result.values = ctx
        .params
        .param_infos()
        .into_iter()
        .map(|info| (info.id, ctx.get_param_plain(info.id)))
        .collect();
    if result.source_helm.is_some() && !result.changes.contains("bearbeitet") {
        result.changes.push_str("; in Helmira bearbeitet");
    }
    result
}

fn valid_preset_name(name: &str) -> bool {
    !name.is_empty()
        && name != "."
        && name != ".."
        && !name
            .chars()
            .any(|c| "\\/:*?\"<>|".contains(c) || c.is_control())
}

fn scope_path(samples: &[f32]) -> String {
    use std::fmt::Write;
    if samples.is_empty() {
        return "M 0 20 L 100 20".into();
    }
    let mut path = String::with_capacity(samples.len() * 14);
    for (i, sample) in samples.iter().enumerate() {
        let x = if samples.len() == 1 {
            0.0
        } else {
            i as f32 * 100.0 / (samples.len() - 1) as f32
        };
        let y = 20.0 - sample.clamp(-1.0, 1.0) * 16.0;
        let _ = write!(path, "{} {x:.2} {y:.2} ", if i == 0 { 'M' } else { 'L' });
    }
    path
}
