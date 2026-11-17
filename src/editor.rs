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
            {
                use crate::controls::helmira_controls;
                macro_rules! bind_plain {
                    ($(($stem:ident, $id:literal, $_alias:ident);)*) => {
                        paste::paste! {
                            $(
                                ui.[<on_ $stem _changed>](automation_handler(ctx.clone(), $id));
                            )*
                        }
                    };
                }
                helmira_controls!(bind_plain);
            }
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
            {
                use crate::controls::helmira_controls;
                macro_rules! sync_plain_row {
                    ($(($stem:ident, $id:literal, $_alias:ident);)*) => {
                        paste::paste! {
                            $(
                                sync_plain(ui.[<get_ $stem>](), ctx, $id, |value| ui.[<set_ $stem>](value));
                            )*
                        }
                    };
                }
                helmira_controls!(sync_plain_row);
            }
            {
                let value = ctx.get_param_plain(24u32);
                if value.is_finite() {
                    ui.set_ui_osc1_harm(value > 0.5);
                }
            }
            {
                let value = ctx.get_param_plain(27u32);
                if value.is_finite() {
                    ui.set_ui_osc2_harm(value > 0.5);
                }
            }
            {
                let value = ctx.get_param_plain(142u32);
                if value.is_finite() {
                    ui.set_ui_filter_on(value > 0.5);
                }
            }
            {
                let value = ctx.get_param_plain(186u32);
                if value.is_finite() {
                    ui.set_ui_filter_tanh(value > 0.5);
                }
            }
            {
                let value = ctx.get_param_plain(150u32);
                if value.is_finite() {
                    ui.set_ui_stutter_on(value > 0.5);
                }
            }
            {
                let value = ctx.get_param_plain(158u32);
                if value.is_finite() {
                    ui.set_ui_formant_on(value > 0.5);
                }
            }
            {
                let value = ctx.get_param_plain(161u32);
                if value.is_finite() {
                    ui.set_ui_dist_on(value > 0.5);
                }
            }
            {
                let value = ctx.get_param_plain(165u32);
                if value.is_finite() {
                    ui.set_ui_delay_on(value > 0.5);
                }
            }
            {
                let value = ctx.get_param_plain(198u32);
                if value.is_finite() {
                    ui.set_ui_delay_style(value > 0.5);
                }
            }
            {
                let value = ctx.get_param_plain(171u32);
                if value.is_finite() {
                    ui.set_ui_reverb_on(value > 0.5);
                }
            }
            {
                let value = ctx.get_param_plain(178u32);
                if value.is_finite() {
                    ui.set_ui_arp_on(value > 0.5);
                }
            }
            {
                let value = ctx.get_param_plain(192u32);
                if value.is_finite() {
                    ui.set_ui_arp_latch(value > 0.5);
                }
            }
            {
                #[allow(clippy::cast_possible_truncation)]
                let value = ctx.get_param_plain(16u32) as f32;
                if value.is_finite() {
                    ui.set_ui_sub_octave(value.round() as i32);
                }
            }
            {
                #[allow(clippy::cast_possible_truncation)]
                let value = ctx.get_param_plain(148u32) as f32;
                if value.is_finite() {
                    ui.set_ui_style(value.round() as i32);
                }
            }
            {
                #[allow(clippy::cast_possible_truncation)]
                let value = ctx.get_param_plain(149u32) as f32;
                if value.is_finite() {
                    ui.set_ui_shelf(value.round() as i32);
                }
            }
            {
                #[allow(clippy::cast_possible_truncation)]
                let value = ctx.get_param_plain(106u32) as f32;
                if value.is_finite() {
                    ui.set_ui_step_sync(value.round() as i32);
                }
            }
            {
                #[allow(clippy::cast_possible_truncation)]
                let value = ctx.get_param_plain(108u32) as f32;
                if value.is_finite() {
                    ui.set_ui_step_retrigger(value.round() as i32);
                }
            }
            {
                #[allow(clippy::cast_possible_truncation)]
                let value = ctx.get_param_plain(191u32) as f32;
                if value.is_finite() {
                    ui.set_ui_step_play_mode(value.round() as i32);
                }
            }
            {
                #[allow(clippy::cast_possible_truncation)]
                let value = ctx.get_param_plain(152u32) as f32;
                if value.is_finite() {
                    ui.set_ui_stutter_sync(value.round() as i32);
                }
            }
            {
                #[allow(clippy::cast_possible_truncation)]
                let value = ctx.get_param_plain(155u32) as f32;
                if value.is_finite() {
                    ui.set_ui_stutter_resamp_sync(value.round() as i32);
                }
            }
            {
                #[allow(clippy::cast_possible_truncation)]
                let value = ctx.get_param_plain(162u32) as f32;
                if value.is_finite() {
                    ui.set_ui_dist_type(value.round() as i32);
                }
            }
            {
                #[allow(clippy::cast_possible_truncation)]
                let value = ctx.get_param_plain(169u32) as f32;
                if value.is_finite() {
                    ui.set_ui_delay_sync(value.round() as i32);
                }
            }
            {
                #[allow(clippy::cast_possible_truncation)]
                let value = ctx.get_param_plain(40u32) as f32;
                if value.is_finite() {
                    ui.set_ui_poly_lfo_sync(value.round() as i32);
                }
            }
            {
                #[allow(clippy::cast_possible_truncation)]
                let value = ctx.get_param_plain(45u32) as f32;
                if value.is_finite() {
                    ui.set_ui_mono_lfo1_sync(value.round() as i32);
                }
            }
            {
                #[allow(clippy::cast_possible_truncation)]
                let value = ctx.get_param_plain(47u32) as f32;
                if value.is_finite() {
                    ui.set_ui_mono_lfo1_retrigger(value.round() as i32);
                }
            }
            {
                #[allow(clippy::cast_possible_truncation)]
                let value = ctx.get_param_plain(51u32) as f32;
                if value.is_finite() {
                    ui.set_ui_mono_lfo2_sync(value.round() as i32);
                }
            }
            {
                #[allow(clippy::cast_possible_truncation)]
                let value = ctx.get_param_plain(53u32) as f32;
                if value.is_finite() {
                    ui.set_ui_mono_lfo2_retrigger(value.round() as i32);
                }
            }
            {
                #[allow(clippy::cast_possible_truncation)]
                let value = ctx.get_param_plain(180u32) as f32;
                if value.is_finite() {
                    ui.set_ui_arp_sync(value.round() as i32);
                }
            }
            {
                #[allow(clippy::cast_possible_truncation)]
                let value = ctx.get_param_plain(184u32) as f32;
                if value.is_finite() {
                    ui.set_ui_arp_pattern(value.round() as i32);
                }
            }
            {
                #[allow(clippy::cast_possible_truncation)]
                let value = ctx.get_param_plain(194u32) as f32;
                if value.is_finite() {
                    ui.set_ui_smooth_rnd_sync(value.round() as i32);
                }
            }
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
