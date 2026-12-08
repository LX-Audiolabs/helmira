use std::sync::atomic::Ordering;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use std::{
    cell::{Cell, RefCell},
    path::PathBuf,
    rc::Rc,
};

use aura::prelude::*;
use aura_editor::typed::{LxPluginContext, LxSlintEditor};
use aura_editor::ui_zoom::{UiZoom, apply_ui_zoom};

use crate::preset_browser::{Catalog, Entry as PresetEntry};
use crate::{HelmiraParams, load_mod_source_display, load_playhead};
use crate::{file_dialog, preset};

#[cfg(test)]
mod mod_route_editor_tests {
    use super::*;

    slint::slint! {
        #[edition = "1.19"]
        import { FilterHBar, FilterVBar } from "ui/filter_response.slint";
        import { LxModulation } from "crates/lx-ui-slint/ui/lx-modulation.slint";
        export component SpanProbe inherits Window {
            in property <int> source: 0;
            in property <float> amount: 0.25;
            in property <float> base: 0.5;
            in property <bool> unipolar: true;
            in property <float> minimum: 0;
            in property <float> maximum: 1;
            in property <int> destination: 2;
            in-out property <[float]> scales <=> LxModulation.destination-scales;
            in-out property <[int]> domains <=> LxModulation.destination-domains;
            out property <float> low: bar.depth-lo;
            out property <float> high: bar.depth-hi;
            out property <float> vertical-low: vertical.depth-lo;
            out property <float> vertical-high: vertical.depth-hi;
            bar := FilterHBar {
                value: root.base;
                minimum: root.minimum; maximum: root.maximum;
                mod-dest-id: root.destination;
                mod-armed-source: root.source;
                mod-current-amount: root.amount;
                mod-source-unipolar: root.unipolar;
            }
            vertical := FilterVBar {
                value: root.base;
                minimum: root.minimum; maximum: root.maximum;
                mod-dest-id: root.destination;
                mod-armed-source: root.source;
                mod-current-amount: root.amount;
                mod-source-unipolar: root.unipolar;
            }
        }
    }

    slint::slint! {
        #[edition = "1.19"]
        import { DragValue } from "ui/drag_value.slint";
        export component NumericProbe inherits Window {
            width: 120px;
            height: 70px;
            in-out property <float> value: 9;
            in property <float> minimum: 0;
            in property <float> maximum: 11;
            in property <float> step: 1;
            in property <int> armed-source: -1;
            DragValue {
                x: 10px;
                y: 10px;
                width: 48px;
                height: 20px;
                value <=> root.value;
                minimum: root.minimum;
                maximum: root.maximum;
                step: root.step;
                mod-armed-source: root.armed-source;
                mod-dest-id: 49;
                choices: ["32/1", "16/1", "8/1", "4/1", "2/1", "1/1", "1/2", "1/4", "1/8", "1/16", "1/32", "1/64"];
            }
        }
    }

    fn click_numeric(ui: &NumericProbe) {
        click_numeric_button(ui, slint::platform::PointerEventButton::Left);
    }

    fn click_numeric_button(ui: &NumericProbe, button: slint::platform::PointerEventButton) {
        let position = slint::LogicalPosition::new(30.0, 20.0);
        ui.window()
            .dispatch_event(slint::platform::WindowEvent::PointerMoved { position });
        ui.window()
            .dispatch_event(slint::platform::WindowEvent::PointerPressed { position, button });
        ui.window()
            .dispatch_event(slint::platform::WindowEvent::PointerReleased { position, button });
    }

    #[test]
    fn clicking_a_numeric_tempo_button_advances_one_step() {
        i_slint_backend_testing::init_no_event_loop();
        let ui = NumericProbe::new().unwrap();
        click_numeric(&ui);
        assert_eq!(ui.get_value(), 10.0);
    }

    #[test]
    fn right_clicking_a_numeric_tempo_button_steps_down_one() {
        i_slint_backend_testing::init_no_event_loop();
        let ui = NumericProbe::new().unwrap();
        assert_eq!(ui.get_value(), 9.0); // 1/16
        click_numeric_button(&ui, slint::platform::PointerEventButton::Right);
        assert_eq!(ui.get_value(), 8.0); // 1/8
    }

    #[test]
    fn clicking_a_continuous_numeric_button_changes_its_value() {
        i_slint_backend_testing::init_no_event_loop();
        let ui = NumericProbe::new().unwrap();
        ui.set_minimum(0.0);
        ui.set_maximum(1.0);
        ui.set_step(0.0);
        ui.set_value(0.5);
        click_numeric(&ui);
        assert!((ui.get_value() - 0.51).abs() < 1e-6);
    }

    #[test]
    fn clicking_armed_numeric_field_does_not_change_the_base_value() {
        i_slint_backend_testing::init_no_event_loop();
        let ui = NumericProbe::new().unwrap();
        ui.set_armed_source(2);
        click_numeric(&ui);
        assert_eq!(ui.get_value(), 9.0);
    }

    #[test]
    fn dragging_a_numeric_tempo_button_keeps_step_control() {
        i_slint_backend_testing::init_no_event_loop();
        let ui = NumericProbe::new().unwrap();
        let position = slint::LogicalPosition::new(30.0, 20.0);
        ui.window()
            .dispatch_event(slint::platform::WindowEvent::PointerMoved { position });
        ui.window()
            .dispatch_event(slint::platform::WindowEvent::PointerPressed {
                position,
                button: slint::platform::PointerEventButton::Left,
            });
        for y in [24.0, 28.0] {
            ui.window()
                .dispatch_event(slint::platform::WindowEvent::PointerMoved {
                    position: slint::LogicalPosition::new(30.0, y),
                });
        }
        ui.window()
            .dispatch_event(slint::platform::WindowEvent::PointerReleased {
                position: slint::LogicalPosition::new(30.0, 28.0),
                button: slint::platform::PointerEventButton::Left,
            });
        assert_eq!(ui.get_value(), 8.0);
    }

    slint::slint! {
        #[edition = "1.19"]
        import { AdsrDisplay } from "ui/adsr_display.slint";
        export component EnvelopeProbe inherits Window {
            width: 320px;
            height: 120px;
            in-out property <float> a: 0;
            in-out property <float> d: 0;
            in-out property <float> r: 0;
            out property <float> peak: env.peak-x;
            out property <float> decay: env.decay-x;
            out property <float> release: env.release-x;
            env := AdsrDisplay { a <=> root.a; d <=> root.d; r <=> root.r; }
        }
    }

    #[test]
    fn adsr_geometry_uses_fixed_helm_stage_ranges() {
        i_slint_backend_testing::init_no_event_loop();
        let ui = EnvelopeProbe::new().unwrap();
        ui.set_a(4.0);
        ui.set_d(4.0);
        ui.set_r(4.0);
        let peak = ui.get_peak();
        let decay = ui.get_decay();
        let end = ui.get_release();
        assert!(
            (end - 50.5).abs() < 0.001,
            "half of each time control uses half the graph"
        );
        ui.set_r(16.0);
        assert_eq!(ui.get_peak(), peak, "release must not move attack");
        assert_eq!(ui.get_decay(), decay, "release must not move decay");
        assert!((ui.get_release() - end - 16.83).abs() < 0.001);
        for (a, d, r) in [(0.0, 0.0, 0.0), (0.2, 12.0, 0.2), (16.0, 16.0, 16.0)] {
            ui.set_a(a);
            ui.set_d(d);
            ui.set_r(r);
            assert!(ui.get_peak() <= ui.get_decay());
            assert!(ui.get_decay() <= ui.get_release());
            assert!(ui.get_release() <= 100.001);
        }
        assert!((ui.get_release() - 100.0).abs() < 0.001);
    }

    slint::slint! {
        #[edition = "1.19"]
        import { FilterResponse } from "ui/filter_response.slint";
        export component FilterCurveProbe inherits Window {
            in property <bool> clip-enabled: false;
            in property <float> style: 0;
            in property <float> engine: 0;
            in property <float> drive: 0;
            in property <float> resonance: 0.5;
            out property <string> curve: graph.curve-path;
            graph := FilterResponse {
                soft-clip: root.clip-enabled; style: root.style; engine: root.engine;
                drive: root.drive; resonance: root.resonance; cutoff: 80;
            }
        }
    }

    slint::slint! {
        #[edition = "1.19"]
        import { FilterResponse, FilterHBar, FilterVBar } from "ui/filter_response.slint";
        // Mirrors the live filter panel: two-way graph/bar bind, host writes stay live.
        export component FilterGraphBarProbe inherits Window {
            in-out property <float> cutoff: 80;
            in-out property <float> resonance: 0.5;
            out property <float> graph-cutoff: graph.cutoff;
            out property <float> graph-resonance: graph.resonance;
            out property <float> bar-cutoff: cutoff-bar.value;
            out property <float> bar-resonance: res-bar.value;
            callback drag-graph(float, float);
            drag-graph(c, r) => {
                graph.cutoff = c;
                graph.resonance = r;
                graph.cutoff_changed(c);
                graph.resonance_changed(r);
            }
            graph := FilterResponse {
                cutoff <=> root.cutoff;
                resonance <=> root.resonance;
                cutoff_changed(v) => {
                    root.cutoff = v;
                }
                resonance_changed(v) => {
                    root.resonance = v;
                }
            }
            cutoff-bar := FilterHBar {
                value <=> root.cutoff;
                minimum: 28; maximum: 127; default-value: 80;
                changed(v) => {
                    root.cutoff = v;
                }
            }
            res-bar := FilterVBar {
                value <=> root.resonance;
                minimum: 0; maximum: 1; default-value: 0.5;
                changed(v) => {
                    root.resonance = v;
                }
            }
        }
    }

    fn path_peak_y(path: &slint::SharedString) -> f32 {
        path.split_whitespace()
            .filter_map(|token| token.parse::<f32>().ok())
            .skip(1)
            .step_by(2)
            .fold(f32::MAX, f32::min)
    }

    #[test]
    fn filter_graph_drag_keeps_bars_in_sync_and_host_writes_still_move_graph() {
        i_slint_backend_testing::init_no_event_loop();
        let ui = FilterGraphBarProbe::new().unwrap();
        ui.invoke_drag_graph(100.0, 0.8);
        assert!((ui.get_bar_cutoff() - 100.0).abs() < 1e-4);
        assert!((ui.get_bar_resonance() - 0.8).abs() < 1e-4);
        ui.set_cutoff(60.0);
        ui.set_resonance(0.2);
        assert!((ui.get_graph_cutoff() - 60.0).abs() < 1e-4);
        assert!((ui.get_graph_resonance() - 0.2).abs() < 1e-4);
        assert!((ui.get_bar_cutoff() - 60.0).abs() < 1e-4);
        assert!((ui.get_bar_resonance() - 0.2).abs() < 1e-4);
    }

    #[test]
    fn sal_graph_peak_is_sharper_than_svf_at_full_resonance() {
        i_slint_backend_testing::init_no_event_loop();
        let ui = FilterCurveProbe::new().unwrap();
        ui.set_resonance(1.0);
        ui.set_engine(0.0);
        let svf_peak = path_peak_y(&ui.get_curve());
        ui.set_engine(2.0);
        let sal_peak = path_peak_y(&ui.get_curve());
        // Display clips at +24 dB; Helm Q=16 already sits on the ceiling (~y=0).
        // Q~2 paints mid-graph (~y=33). Q~50 must pin SAL to the same ceiling.
        assert!(
            sal_peak < 5.0,
            "SAL sketch Q~50 must pin the peak to the top: svf={svf_peak} sal={sal_peak}"
        );
    }

    #[test]
    fn filter_graph_does_not_invent_a_linear_soft_clip_response_shift() {
        i_slint_backend_testing::init_no_event_loop();
        let ui = FilterCurveProbe::new().unwrap();
        for style in [0.0, 1.0, 2.0] {
            ui.set_style(style);
            ui.set_clip_enabled(false);
            let linear = ui.get_curve();
            ui.set_clip_enabled(true);
            assert_eq!(
                ui.get_curve(),
                linear,
                "style {style}: DSC is nonlinear, not an EQ lift"
            );
        }
    }

    slint::slint! {
        #[edition = "1.19"]
        import { AdsrStageBar } from "ui/adsr_display.slint";
        export component AdsrHoverProbe inherits Window {
            in-out property <float> value: 0.5;
            out property <string> hover: bar.hover-display;
            bar := AdsrStageBar {
                hover-label: "Amp Attack";
                quadratic: true;
                value <=> root.value;
                minimum: 0; maximum: 16;
            }
        }
    }

    slint::slint! {
        #[edition = "1.19"]
        import { StepBar } from "ui/step_sequencer.slint";
        export component StepHoverProbe inherits Window {
            in-out property <float> value: 0.0;
            out property <string> hover: bar.hover-display;
            bar := StepBar {
                step-index: 1;
                value <=> root.value;
            }
        }
    }

    #[test]
    fn adsr_hover_rounds_to_two_decimals() {
        i_slint_backend_testing::init_no_event_loop();
        let ui = AdsrHoverProbe::new().unwrap();
        ui.set_value(0.12345678);
        assert_eq!(ui.get_hover().as_str(), "Amp Attack: 0.12 s");
    }

    #[test]
    fn step_hover_rounds_to_two_decimals() {
        i_slint_backend_testing::init_no_event_loop();
        let ui = StepHoverProbe::new().unwrap();
        ui.set_value(0.12345678);
        assert_eq!(ui.get_hover().as_str(), "Step 1: 0.12");
    }

    #[test]
    fn shelf_graph_includes_input_drive_gain() {
        i_slint_backend_testing::init_no_event_loop();
        let ui = FilterCurveProbe::new().unwrap();
        ui.set_style(2.0);
        let first_y = |path: slint::SharedString| -> f32 {
            path.split_whitespace().nth(2).unwrap().parse().unwrap()
        };
        let zero_db = first_y(ui.get_curve());
        ui.set_drive(6.0);
        let six_db = first_y(ui.get_curve());
        assert!((zero_db - six_db - 100.0 * 6.0 / 54.0).abs() < 1e-4);
    }

    #[test]
    fn editor_accepts_the_build_version() {
        i_slint_backend_testing::init_no_event_loop();
        let ui = AppWindow::new().unwrap();
        ui.set_version(env!("CARGO_PKG_VERSION").into());
        assert_eq!(ui.get_version().as_str(), env!("CARGO_PKG_VERSION"));
    }

    #[test]
    fn full_table_param_indication_syncs_core_and_edge_controls() {
        use crate::Helmira;
        use crate::controls::PLAIN_IDS;

        i_slint_backend_testing::init_no_event_loop();
        let ui = AppWindow::new().unwrap();
        let params = HelmiraParams::default();

        // Prop/sync smoke across table IDs (wired rim: master/amp_a/cutoff/width;
        // prop-only still host-mappable: route amt, delay_on, delay_steps_r).
        type IndicationGetter = fn(&AppWindow) -> i32;
        const SAMPLES: &[(u32, IndicationGetter)] = &[
            (1, AppWindow::get_master_indication),
            (2, AppWindow::get_amp_a_indication),
            (56, AppWindow::get_route_01_amt_indication),
            (143, AppWindow::get_cutoff_indication),
            (165, AppWindow::get_delay_on_indication),
            (206, AppWindow::get_stereo_width_indication),
            (221, AppWindow::get_delay_steps_r_indication),
        ];

        for &(id, getter) in SAMPLES {
            assert!(
                PLAIN_IDS.contains(&id),
                "sample id {id} missing from helmira_controls"
            );
            assert_eq!(getter(&ui), 0);
            Helmira::on_param_mapping(&params, id, true);
            Helmira::on_param_automation(&params, id, 1);
            sync_param_indications(&ui, &params);
            assert_eq!(getter(&ui), 3, "id {id} should show mapped|automation");
            Helmira::on_param_mapping(&params, id, false);
            Helmira::on_param_automation(&params, id, 0);
            sync_param_indications(&ui, &params);
            assert_eq!(getter(&ui), 0, "id {id} should clear");
        }
    }

    fn click_logo_menu(ui: &AppWindow, x: f32, y: f32) {
        let position = slint::LogicalPosition::new(x, y);
        ui.window()
            .dispatch_event(slint::platform::WindowEvent::PointerMoved { position });
        ui.window()
            .dispatch_event(slint::platform::WindowEvent::PointerPressed {
                position,
                button: slint::platform::PointerEventButton::Left,
            });
        ui.window()
            .dispatch_event(slint::platform::WindowEvent::PointerReleased {
                position,
                button: slint::platform::PointerEventButton::Left,
            });
    }

    #[test]
    fn logo_credit_click_requests_website_and_closes_without_changing_zoom() {
        i_slint_backend_testing::init_no_event_loop();
        let ui = AppWindow::new().unwrap();
        ui.show().unwrap();
        let requests = Rc::new(Cell::new(0));
        let callback_requests = requests.clone();
        ui.on_helm_website_requested(move || callback_requests.set(callback_requests.get() + 1));
        click_logo_menu(&ui, 84.0, 28.0);
        assert_eq!(requests.get(), 0);
        click_logo_menu(&ui, 90.0, 188.0);
        assert_eq!(requests.get(), 1);
        assert_eq!(ui.get_ui_zoom_percent(), 100);
        click_logo_menu(&ui, 90.0, 188.0);
        assert_eq!(requests.get(), 1, "link menu closes after click");
    }

    #[test]
    fn logo_credit_keeps_zoom_selection_separate_from_website() {
        i_slint_backend_testing::init_no_event_loop();
        let ui = AppWindow::new().unwrap();
        ui.show().unwrap();
        let requests = Rc::new(Cell::new(0));
        let callback_requests = requests.clone();
        ui.on_helm_website_requested(move || callback_requests.set(callback_requests.get() + 1));
        let zoom = Rc::new(Cell::new(100));
        let callback_zoom = zoom.clone();
        ui.on_ui_zoom_changed(move |value| callback_zoom.set(value));
        click_logo_menu(&ui, 84.0, 28.0);
        click_logo_menu(&ui, 80.0, 77.0);
        assert_eq!(ui.get_ui_zoom_percent(), 75);
        assert_eq!(zoom.get(), 75);
        assert_eq!(requests.get(), 0);
    }

    #[test]
    fn delay_steps_unit_control_links_bases_and_selects_straight_tempo() {
        i_slint_backend_testing::init_no_event_loop();
        let ui = AppWindow::new().unwrap();
        ui.set_delay_tempo(9.0);
        ui.set_delay_tempo_r(8.0);
        ui.set_delay_sync(2.0);
        ui.set_ui_delay_sync(2);
        let edits = Rc::new(RefCell::new(Vec::new()));
        for (id, right) in [(170, false), (218, true)] {
            let edits = edits.clone();
            let callback = move |value| edits.borrow_mut().push((id, value));
            if right {
                ui.on_delay_tempo_r_changed(callback);
            } else {
                ui.on_delay_tempo_changed(callback);
            }
        }
        let sync_edits = edits.clone();
        ui.on_delay_sync_changed(move |value| sync_edits.borrow_mut().push((169, value)));
        ui.invoke_set_delay_grid_unit(10.0);
        assert_eq!(ui.get_delay_tempo(), 10.0);
        assert_eq!(ui.get_delay_tempo_r(), 10.0);
        assert_eq!(ui.get_delay_sync(), 1.0);
        assert_eq!(ui.get_ui_delay_sync(), 1);
        assert_eq!(*edits.borrow(), vec![(170, 10.0), (218, 10.0), (169, 1.0)]);
        edits.borrow_mut().clear();
        let steps_edits = edits.clone();
        ui.on_delay_steps_r_changed(move |value| steps_edits.borrow_mut().push((221, value)));
        ui.invoke_set_delay_grid_steps(true, 7.0);
        assert_eq!(ui.get_delay_steps_r(), 7.0);
        assert_eq!(*edits.borrow(), vec![(221, 7.0)]);
    }

    #[test]
    fn modulation_span_uses_destination_units_instead_of_the_full_control_range() {
        i_slint_backend_testing::init_no_event_loop();
        let ui = SpanProbe::new().unwrap();
        let scales = (0..=85).map(crate::voice::route_scale).collect::<Vec<_>>();
        ui.set_scales(slint::ModelRc::new(slint::VecModel::from(scales)));
        for (destination, minimum, maximum, base, amount, target) in [
            (2, 28.0, 127.0, 80.0, 0.25, 104.75),
            (11, -1.0, 1.0, 0.0, 0.5, 1.0),
            (52, -1.0, 1.0, 0.0, -0.5, -1.0),
            (16, -1.0, 1.0, 0.0, 0.5, 1.0),
            (2, 28.0, 127.0, 28.0, 1.0, 127.0),
            (2, 28.0, 127.0, 127.0, -1.0, 28.0),
            (64, 0.01, 20.0, 0.01, 1.0, 20.0),
            (77, 0.0, 1.0, 0.0, 1.0, 1.0),
        ] {
            ui.set_destination(destination);
            ui.set_minimum(minimum);
            ui.set_maximum(maximum);
            ui.set_base(base);
            ui.set_amount(amount);
            let a = (base - minimum) / (maximum - minimum);
            let b = (target - minimum) / (maximum - minimum);
            let expected = (a.min(b), a.max(b));
            for actual in [
                (ui.get_low(), ui.get_high()),
                (ui.get_vertical_low(), ui.get_vertical_high()),
            ] {
                assert!(
                    (actual.0 - expected.0).abs() < 1e-5 && (actual.1 - expected.1).abs() < 1e-5,
                    "destination {destination}: {actual:?}, expected {expected:?}"
                );
            }
        }
    }

    #[test]
    fn envelope_depth_starts_at_base_instead_of_mirroring() {
        i_slint_backend_testing::init_no_event_loop();
        let ui = SpanProbe::new().unwrap();
        let editor = AppWindow::new().unwrap();
        for source in 0..14 {
            editor.set_armed_mod_src(source);
            let unipolar = editor.invoke_route_source_is_unipolar(2);
            assert_eq!(unipolar, matches!(source, 0..=2 | 9..=12));
            ui.set_source(source);
            ui.set_unipolar(unipolar);
            for (amount, low, high) in if unipolar {
                [(0.25, 0.5, 0.75), (-0.25, 0.25, 0.5)]
            } else {
                [(0.25, 0.25, 0.75), (-0.25, 0.25, 0.75)]
            } {
                ui.set_amount(amount);
                assert_eq!((ui.get_low(), ui.get_high()), (low, high));
                assert_eq!((ui.get_vertical_low(), ui.get_vertical_high()), (low, high));
            }
        }
        for (unipolar, amount, low, high) in [
            (true, 1.0, 0.5, 1.0),
            (true, -1.0, 0.0, 0.5),
            (false, 1.0, 0.0, 1.0),
            (true, 0.0, 0.5, 0.5),
        ] {
            ui.set_unipolar(unipolar);
            ui.set_amount(amount);
            assert_eq!((ui.get_low(), ui.get_high()), (low, high));
        }
    }

    slint::slint! {
        #[edition = "1.19"]
        import { LxModulation } from "crates/lx-ui-slint/ui/lx-modulation.slint";
        export component ModulationMappingProbe inherits Window {
            in-out property <[float]> scales <=> LxModulation.destination-scales;
            in-out property <[int]> domains <=> LxModulation.destination-domains;
            in property <float> base;
            in property <float> delta;
            in property <int> destination;
            in property <float> minimum;
            in property <float> maximum: 1;
            in property <bool> logarithmic: false;
            in property <bool> quadratic: false;
            in property <float> step: 0;
            out property <float> mapped: LxModulation.position(root.base, root.delta,
                root.destination, root.minimum, root.maximum, root.logarithmic, root.quadratic, root.step);
        }
    }

    #[test]
    fn modulation_display_tracks_modern_and_legacy_parameter_domains() {
        i_slint_backend_testing::init_no_event_loop();
        let editor = AppWindow::new().unwrap();
        let params = HelmiraParams::default();
        let ui = ModulationMappingProbe::new().unwrap();
        for (legacy, destination, base, delta, minimum, maximum, log, quadratic, step, expected) in [
            (false, 18, 1.0, 0.25, 0.0, 16.0, false, true, 0.0, 0.5),
            (
                true,
                18,
                1.0,
                0.25,
                0.0,
                16.0,
                false,
                true,
                0.0,
                (2.0_f32 / 16.0).sqrt(),
            ),
            (
                false,
                45,
                2.0,
                1.0 / 13.0,
                0.0078125,
                64.0,
                true,
                false,
                0.0,
                9.0 / 13.0,
            ),
            (
                true,
                45,
                2.0,
                0.05,
                0.0078125,
                64.0,
                true,
                false,
                0.0,
                (3.0_f32 * 128.0).log2() / 13.0,
            ),
            (
                true,
                45,
                18.0,
                0.5,
                0.0078125,
                64.0,
                true,
                false,
                0.0,
                (20.0_f32 * 128.0).log2() / 13.0,
            ),
            (
                false,
                65,
                1.0,
                1.0 / 13.0,
                0.01,
                64.0,
                true,
                false,
                0.0,
                200.0_f32.ln() / 6400.0_f32.ln(),
            ),
            (false, 8, 0.2, 0.5, -1.0, 1.0, false, false, 0.0, 1.0),
            (false, 9, 0.0, 0.01, -48.0, 48.0, false, false, 1.0, 0.51),
            (false, 42, 0.0, 0.01, -24.0, 24.0, false, false, 1.0, 0.51),
            (
                false,
                53,
                2.0,
                0.01,
                0.0,
                48.0,
                false,
                false,
                1.0,
                2.48 / 48.0,
            ),
            (false, 55, 0.2, 0.5, 0.0, 1.0, false, false, 0.0, 0.3),
            (false, 55, 0.0, 0.5, 0.0, 1.0, false, false, 0.0, 0.0),
            (false, 18, 0.01, -0.5, 0.0, 16.0, false, true, 0.0, 0.0),
            (
                false,
                34,
                3.0,
                0.1,
                1.0,
                15.0,
                false,
                false,
                1.0,
                3.0 / 14.0,
            ),
        ] {
            params.legacy_modulation.store(legacy, Ordering::Relaxed);
            sync_modulation_display(&editor, &params);
            ui.set_scales(editor.get_mod_destination_scales());
            ui.set_domains(editor.get_mod_destination_domains());
            ui.set_destination(destination);
            ui.set_base(base);
            ui.set_delta(delta);
            ui.set_minimum(minimum);
            ui.set_maximum(maximum);
            ui.set_logarithmic(log);
            ui.set_quadratic(quadratic);
            ui.set_step(step);
            assert!(
                (ui.get_mapped() - expected).abs() < 1e-5,
                "legacy={legacy}, destination={destination}: {} != {expected}",
                ui.get_mapped()
            );
        }
    }

    #[test]
    fn disarmed_span_follows_primary_route_source_and_signed_amount() {
        i_slint_backend_testing::init_no_event_loop();
        let editor = AppWindow::new().unwrap();
        let ui = SpanProbe::new().unwrap();
        editor.set_route_01_src(0.0);
        editor.set_route_01_dst(2.0);
        editor.set_route_01_amt(-0.25);
        editor.set_route_02_src(3.0);
        editor.set_route_02_dst(2.0);
        editor.set_route_02_amt(0.125);
        for (source, amount, low, high) in [
            (0.0, -0.25, 0.25, 0.5),
            (3.0, -0.25, 0.25, 0.75),
            (2.0, 0.25, 0.5, 0.75),
        ] {
            editor.set_route_01_src(source);
            editor.set_route_01_amt(amount);
            assert_eq!(editor.invoke_route_source_for(-1, 2), source as i32);
            ui.set_source(-1);
            ui.set_unipolar(editor.invoke_route_source_is_unipolar(2));
            ui.set_amount(editor.invoke_route_amount_for(-1, 2));
            assert_eq!((ui.get_low(), ui.get_high()), (low, high));
        }
        editor.set_route_01_amt(0.0);
        assert_eq!(editor.invoke_route_source_for(-1, 2), 3);
        assert!(!editor.invoke_route_source_is_unipolar(2));
        editor.set_route_02_amt(0.0);
        assert_eq!(editor.invoke_route_source_for(-1, 2), -1);
        assert_eq!(editor.invoke_route_amount_for(-1, 2), 0.0);
        editor.set_armed_mod_src(1);
        assert!(editor.invoke_route_source_is_unipolar(2));
        assert_eq!(editor.invoke_route_source_for(1, 2), 1);
    }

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
    fn route_amount_sync_keeps_changes_below_base_epsilon() {
        assert!(plain_sync_required(0.0, 0.00005, 56));
        assert!(plain_sync_required(0.0002, 0.00005, 56));
        assert!(plain_sync_required(0.0, 0.0000005, 56));
        assert!(plain_sync_required(2.49998, 2.50002, 55));
        assert!(!plain_sync_required(0.0, 0.00005, 1));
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

    #[test]
    fn apply_mod_amount_does_not_write_destination_clap_id() {
        let params = HelmiraParams::default();
        let cutoff_before = params.get_plain(143);
        let updates = write_route_plains(2, 3, 2, 0.5);

        assert!(!updates.iter().any(|(id, _)| *id == 143));
        for (id, plain) in updates {
            params.set_plain(id, plain);
        }
        assert_eq!(params.get_plain(60), Some(3.0));
        assert_eq!(params.get_plain(61), Some(2.0));
        assert_eq!(params.get_plain(62), Some(0.5));
        assert_eq!(params.get_plain(143), cutoff_before);
    }

    #[test]
    fn clearing_unmapped_route_when_full_preserves_every_route() {
        let params = Arc::new(HelmiraParams::default());
        for slot in 0..EDITABLE_ROUTE_COUNT {
            let slot_id = u32::try_from(slot).unwrap();
            let first_id = 54 + slot_id * 3;
            params.set_plain(first_id, f64::from(slot_id));
            params.set_plain(first_id + 1, f64::from(slot_id + 1));
            params.set_plain(first_id + 2, 0.25);
        }
        let before: Vec<_> = (54..102).map(|id| params.get_plain(id)).collect();
        let ctx = LxPluginContext::new(params.clone(), PluginContext::new(params.clone()));
        let overwrite_cursor = Cell::new(9);

        apply_mod_amount(&ctx, &overwrite_cursor, 13, 85, 0.0);

        assert_eq!(
            (54..102).map(|id| params.get_plain(id)).collect::<Vec<_>>(),
            before
        );
        assert_eq!(overwrite_cursor.get(), 9);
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

fn route_slot_for_update(
    plains: &RoutePlains,
    src: u16,
    dst: u16,
    amount: f32,
    overwrite_cursor: &mut u8,
) -> Option<usize> {
    if !amount.is_finite() || amount.abs() < 1.0e-6 {
        return plains
            .iter()
            .position(|(route_src, route_dst, route_amount)| {
                route_amount.is_finite()
                    && route_amount.abs() >= 1.0e-6
                    && route_src.is_finite()
                    && route_dst.is_finite()
                    && route_src.round() == f64::from(src)
                    && route_dst.round() == f64::from(dst)
            });
    }
    Some(pick_route_slot(plains, src, dst, overwrite_cursor))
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

const HELM_WEBSITE: &str = "https://tytel.org/helm/";

#[cfg(windows)]
fn open_helm_website() -> bool {
    use windows_sys::Win32::UI::{Shell::ShellExecuteW, WindowsAndMessaging::SW_SHOWNORMAL};
    let url: Vec<u16> = HELM_WEBSITE
        .encode_utf16()
        .chain(std::iter::once(0))
        .collect();
    // SAFETY: ShellExecuteW borrows the live, NUL-terminated UTF-16 URL for this call.
    // Null operation uses the default verb; the remaining optional pointers are null.
    let result = unsafe {
        ShellExecuteW(
            std::ptr::null_mut(),
            std::ptr::null(),
            url.as_ptr(),
            std::ptr::null(),
            std::ptr::null(),
            SW_SHOWNORMAL,
        )
    };
    result as isize > 32
}

#[cfg(not(windows))]
fn open_helm_website() -> bool {
    let launcher = if cfg!(target_os = "macos") {
        "open"
    } else {
        "xdg-open"
    };
    match std::process::Command::new(launcher)
        .arg(HELM_WEBSITE)
        .spawn()
    {
        Ok(mut child) => {
            // Reap the launcher without blocking the editor event loop.
            std::thread::spawn(move || {
                let _ = child.wait();
            });
            true
        }
        Err(_) => false,
    }
}

pub fn create_editor(params: Arc<HelmiraParams>) -> Option<Box<dyn Editor>> {
    let ui_zoom = UiZoom::new(WINDOW_W, WINDOW_H);
    let zoom_build = ui_zoom.clone();
    let scope_history = Arc::new(Mutex::new(Vec::<f32>::new()));
    let peak_display = Arc::new(Mutex::new((0.0f32, 0.0f32)));
    // Last values pushed to Slint — skip set_* when unchanged so AURA dirty-gate can idle.
    let last_ui_peaks = Arc::new(Mutex::new((f32::NAN, f32::NAN)));
    let last_mod_src = Arc::new(Mutex::new([f32::NAN; 14]));
    let last_playhead = Arc::new(Mutex::new((f32::NAN, f32::NAN, f32::NAN, u32::MAX)));
    let last_scope_trace = Arc::new(Mutex::new(String::new()));
    // Live meters (scope/peaks/mod src) capped — continuous audio would dirty every draw.
    let last_meter_paint = Arc::new(Mutex::new(Instant::now() - Duration::from_secs(1)));
    Some(Box::new(LxSlintEditor::new_with_zoom(
        params,
        ui_zoom,
        move |ctx| {
            let ui = AppWindow::new().expect("create Helmira window");
            let weak_ui = ui.as_weak();
            ui.on_helm_website_requested(move || {
                if !open_helm_website()
                    && let Some(ui) = weak_ui.upgrade()
                {
                    ui.set_preset_status("Could not open https://tytel.org/helm/".into());
                }
            });
            ui.set_version(env!("CARGO_PKG_VERSION").into());
            sync_modulation_display(&ui, &ctx.params);
            ui.set_ui_zoom_percent(zoom_build.percent() as i32);
            {
                use crate::controls::helmira_controls;
                macro_rules! seed_alias_control {
                    ($stem:ident, $id:literal, none) => {};
                    ($stem:ident, $id:literal, bool) => {
                        paste::paste! {
                            ui.[<set_ ui_ $stem>](ui.[<get_ $stem>]() > 0.5);
                        }
                    };
                    ($stem:ident, $id:literal, int) => {
                        paste::paste! {
                            #[allow(clippy::cast_possible_truncation)]
                            ui.[<set_ ui_ $stem>](ui.[<get_ $stem>]().round() as i32);
                        }
                    };
                }
                macro_rules! seed_alias {
                    ($(($stem:ident, $id:literal, $alias:ident);)*) => {
                        $(seed_alias_control!($stem, $id, $alias);)*
                    };
                }
                helmira_controls!(seed_alias);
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
            ui.set_preset_author(initial.author.clone().into());
            ui.set_preset_category(initial.category.clone().into());
            let current = Rc::new(RefCell::new(initial));
            let active_path = Rc::new(RefCell::new(None::<PathBuf>));
            let entries = Rc::new(RefCell::new(Vec::<PresetEntry>::new()));
            let catalog = Rc::new(RefCell::new(Catalog::init(&ctx.params)));
            refresh_browser_ui(&ui, &ctx.params, &catalog, &entries);
            {
                let weak = ui.as_weak();
                let entries = entries.clone();
                let catalog = catalog.clone();
                let params = Arc::clone(&ctx.params);
                ui.on_preset_refresh(move || {
                    if let Some(ui) = weak.upgrade() {
                        refresh_browser_ui(&ui, &params, &catalog, &entries);
                    }
                });
            }
            {
                let weak = ui.as_weak();
                let entries = entries.clone();
                let catalog = catalog.clone();
                ui.on_preset_filter_changed(move || {
                    if let Some(ui) = weak.upgrade() {
                        filter_browser_ui(&ui, &catalog.borrow(), &entries);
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
                    let bytes = entry.read();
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
                let current = current.clone();
                let active_path = active_path.clone();
                let entries = entries.clone();
                let catalog = catalog.clone();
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
                    let author = ui.get_preset_author().trim().to_string();
                    let category = ui.get_preset_category().trim().to_string();
                    let preset =
                        current_preset(&ctx, &current.borrow(), name.clone(), author, category);
                    match user_preset_dir().and_then(|dir| {
                        let bytes = preset::serialize_native(&preset, &*ctx.params)?;
                        write_user_preset(&dir, &name, &bytes)
                    }) {
                        Ok(path) => {
                            show_preset(&ui, &preset);
                            ui.set_preset_status(format!("Gespeichert · {name}").into());
                            ui.set_preset_report(
                                format!("User-Preset geschrieben:\n{}", path.display()).into(),
                            );
                            ui.set_preset_menu_open(false);
                            *current.borrow_mut() = preset;
                            *active_path.borrow_mut() = Some(path);
                            refresh_browser_ui(&ui, &ctx.params, &catalog, &entries);
                        }
                        Err(error) => show_preset_error(&ui, "Speichern", &error),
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
            sync_modulation_display(ui, &ctx.params);
            {
                use crate::controls::helmira_controls;
                macro_rules! sync_plain_control {
                    ($stem:ident, $id:literal, none) => {
                        paste::paste! {
                            let _ = sync_plain(ui.[<get_ $stem>](), ctx, $id, |value| ui.[<set_ $stem>](value));
                        }
                    };
                    ($stem:ident, $id:literal, bool) => {
                        paste::paste! {
                            if let Some(value) =
                                sync_plain(ui.[<get_ $stem>](), ctx, $id, |value| ui.[<set_ $stem>](value))
                            {
                                ui.[<set_ ui_ $stem>](value > 0.5);
                            }
                        }
                    };
                    ($stem:ident, $id:literal, int) => {
                        paste::paste! {
                            if let Some(value) =
                                sync_plain(ui.[<get_ $stem>](), ctx, $id, |value| ui.[<set_ $stem>](value))
                            {
                                #[allow(clippy::cast_possible_truncation)]
                                ui.[<set_ ui_ $stem>](value.round() as i32);
                            }
                        }
                    };
                }
                macro_rules! sync_plain_row {
                    ($(($stem:ident, $id:literal, $alias:ident);)*) => {
                        $(sync_plain_control!($stem, $id, $alias);)*
                    };
                }
                helmira_controls!(sync_plain_row);
                sync_param_indications(ui, &ctx.params);
            }
            // Always drain tap so ring doesn't grow while meters are rate-limited.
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
            }
            // Peak atomics must be read every sync (max-hold from audio); display throttle separate.
            let left = f32::from_bits(ctx.params.output_peak_l.swap(0, Ordering::Relaxed));
            let right = f32::from_bits(ctx.params.output_peak_r.swap(0, Ordering::Relaxed));
            {
                let mut display = peak_display
                    .lock()
                    .unwrap_or_else(|error| error.into_inner());
                display.0 = decay_peak(display.0, left);
                display.1 = decay_peak(display.1, right);
            }

            const METER_HZ: Duration = Duration::from_millis(50); // ~20 Hz live meters
            let paint_meters = {
                let mut last = last_meter_paint
                    .lock()
                    .unwrap_or_else(|error| error.into_inner());
                let now = Instant::now();
                if now.duration_since(*last) >= METER_HZ {
                    *last = now;
                    true
                } else {
                    false
                }
            };
            if paint_meters {
                {
                    let history = scope_history
                        .lock()
                        .unwrap_or_else(|error| error.into_inner());
                    let path = scope_path(&history);
                    let mut last_trace = last_scope_trace
                        .lock()
                        .unwrap_or_else(|error| error.into_inner());
                    if *last_trace != path {
                        *last_trace = path.clone();
                        ui.set_output_trace(path.into());
                    }
                }
                {
                    let display = peak_display
                        .lock()
                        .unwrap_or_else(|error| error.into_inner());
                    let mut last = last_ui_peaks
                        .lock()
                        .unwrap_or_else(|error| error.into_inner());
                    if peak_ui_changed(last.0, display.0) {
                        last.0 = display.0;
                        ui.set_output_peak_l(display.0);
                    }
                    if peak_ui_changed(last.1, display.1) {
                        last.1 = display.1;
                        ui.set_output_peak_r(display.1);
                    }
                }
                let mod_sources = load_mod_source_display(&ctx.params);
                let mut last = last_mod_src
                    .lock()
                    .unwrap_or_else(|error| error.into_inner());
                for (index, value) in mod_sources.into_iter().enumerate() {
                    // Quantize so LFO wobble doesn't dirt every 20 Hz tick at float noise.
                    let value = quantize_mod_level(value);
                    if last[index].to_bits() == value.to_bits() {
                        continue;
                    }
                    last[index] = value;
                    match index {
                        0 => ui.set_mod_src_00(value),
                        1 => ui.set_mod_src_01(value),
                        2 => ui.set_mod_src_02(value),
                        3 => ui.set_mod_src_03(value),
                        4 => ui.set_mod_src_04(value),
                        5 => ui.set_mod_src_05(value),
                        6 => ui.set_mod_src_06(value),
                        7 => ui.set_mod_src_07(value),
                        8 => ui.set_mod_src_08(value),
                        9 => ui.set_mod_src_09(value),
                        10 => ui.set_mod_src_10(value),
                        11 => ui.set_mod_src_11(value),
                        12 => ui.set_mod_src_12(value),
                        13 => ui.set_mod_src_13(value),
                        _ => {}
                    }
                }
                let playhead = load_playhead(&ctx.params);
                let quantized = (
                    quantize_playhead(playhead.0),
                    quantize_playhead(playhead.1),
                    quantize_playhead(playhead.2),
                    playhead.3,
                );
                let mut last_ph = last_playhead
                    .lock()
                    .unwrap_or_else(|error| error.into_inner());
                if last_ph.0.to_bits() != quantized.0.to_bits() {
                    last_ph.0 = quantized.0;
                    ui.set_playhead_poly_lfo(quantized.0);
                }
                if last_ph.1.to_bits() != quantized.1.to_bits() {
                    last_ph.1 = quantized.1;
                    ui.set_playhead_mono_lfo1(quantized.1);
                }
                if last_ph.2.to_bits() != quantized.2.to_bits() {
                    last_ph.2 = quantized.2;
                    ui.set_playhead_mono_lfo2(quantized.2);
                }
                if last_ph.3 != quantized.3 {
                    last_ph.3 = quantized.3;
                    ui.set_playhead_step(i32::try_from(quantized.3).unwrap_or(0));
                }
            }
        },
    )))
}

/// Ballistics + snap-to-zero so silent peaks stop dirtying Slint.
fn decay_peak(current: f32, incoming: f32) -> f32 {
    const DECAY: f32 = 0.88;
    const FLOOR: f32 = 1.0 / 512.0;
    let next = incoming.max(current * DECAY).clamp(0.0, 1.0);
    if next < FLOOR { 0.0 } else { next }
}

fn peak_ui_changed(previous: f32, next: f32) -> bool {
    const EPS: f32 = 1.0 / 128.0;
    if !previous.is_finite() {
        return true;
    }
    (previous - next).abs() > EPS || (previous == 0.0) != (next == 0.0)
}

fn quantize_mod_level(value: f32) -> f32 {
    const STEPS: f32 = 64.0;
    if !value.is_finite() {
        return 0.0;
    }
    (value * STEPS).round() / STEPS
}

fn quantize_playhead(value: f32) -> f32 {
    const STEPS: f32 = 256.0;
    if !value.is_finite() || value < 0.0 {
        return -1.0;
    }
    (value.clamp(0.0, 1.0) * STEPS).round() / STEPS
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
    let Some(slot) =
        route_slot_for_update(&plains, src as u16, dst as u16, amount, &mut next_overwrite)
    else {
        return;
    };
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

fn sync_plain(
    current: f32,
    ctx: &LxPluginContext<HelmiraParams>,
    id: u32,
    set: impl FnOnce(f32),
) -> Option<f32> {
    #[allow(clippy::cast_possible_truncation)]
    let value = ctx.get_param_plain(id) as f32;
    if !value.is_finite() {
        return None;
    }
    if plain_sync_required(current, value, id) {
        set(value);
    }
    Some(value)
}

/// Push CLAP param-indication bits (mapped/automation) to every wired control.
fn sync_param_indications(ui: &AppWindow, params: &HelmiraParams) {
    use crate::controls::helmira_controls;
    macro_rules! sync_indication_row {
        ($(($stem:ident, $id:literal, $_alias:ident);)*) => {
            paste::paste! {
                $(
                    {
                        let next = i32::from(params.indication_code($id));
                        if ui.[<get_ $stem _indication>]() != next {
                            ui.[<set_ $stem _indication>](next);
                        }
                    }
                )*
            }
        };
    }
    helmira_controls!(sync_indication_row);
}

fn sync_modulation_display(ui: &AppWindow, params: &HelmiraParams) {
    use slint::Model;
    let legacy = params.legacy_modulation.load(Ordering::Relaxed);
    if ui.get_mod_destination_scales().row_count() == 86 && ui.get_mod_legacy_display() == legacy {
        return;
    }
    let scales = (0..=85)
        .map(|destination| {
            if legacy && matches!(destination, 45 | 57 | 60 | 65) {
                20.0
            } else {
                crate::voice::route_scale(destination)
            }
        })
        .collect::<Vec<_>>();
    let domains = (0..=85)
        .map(|destination| match destination {
            18 | 19 | 21..=23 | 25..=27 | 29 if !legacy => 1,
            45 | 57 | 60 | 65 => {
                if legacy {
                    3
                } else {
                    2
                }
            }
            55 => 4,
            30..=32 | 34 | 36 | 46 | 58 | 61 | 67 | 82..=84 => 5,
            _ => 0,
        })
        .collect::<Vec<_>>();
    ui.set_mod_destination_scales(slint::ModelRc::new(slint::VecModel::from(scales)));
    ui.set_mod_destination_domains(slint::ModelRc::new(slint::VecModel::from(domains)));
    ui.set_mod_legacy_display(legacy);
}

fn plain_sync_required(current: f32, value: f32, id: u32) -> bool {
    let epsilon = if (54..=101).contains(&id) {
        0.0
    } else {
        1.0e-4
    };
    (value - current).abs() > epsilon
}

fn refresh_browser_ui(
    ui: &AppWindow,
    params: &HelmiraParams,
    catalog: &Rc<RefCell<Catalog>>,
    entries: &Rc<RefCell<Vec<PresetEntry>>>,
) {
    let scanned = match user_preset_dir() {
        Ok(dir) => {
            ui.set_preset_folder(dir.display().to_string().into());
            Catalog::scan(&dir, params)
        }
        Err(error) => {
            ui.set_preset_folder(error.into());
            Catalog::init(params)
        }
    };
    ui.set_preset_scan_status(if scanned.skipped == 0 {
        "".into()
    } else {
        format!(
            "{} Dateien/Ordner übersprungen (ungültig, zu groß oder Limit)",
            scanned.skipped
        )
        .into()
    });
    let categories = scanned.categories();
    if !categories
        .iter()
        .any(|category| category == ui.get_preset_filter_category().as_str())
    {
        ui.set_preset_filter_category("".into());
    }
    ui.set_preset_categories(slint::ModelRc::new(slint::VecModel::from(
        categories
            .into_iter()
            .map(slint::SharedString::from)
            .collect::<Vec<_>>(),
    )));
    filter_browser_ui(ui, &scanned, entries);
    *catalog.borrow_mut() = scanned;
}

fn filter_browser_ui(ui: &AppWindow, catalog: &Catalog, entries: &Rc<RefCell<Vec<PresetEntry>>>) {
    let visible = catalog.visible(&ui.get_preset_filter_category(), &ui.get_preset_query());
    let labels = visible
        .iter()
        .map(|entry| entry.label().into())
        .collect::<Vec<_>>();
    *entries.borrow_mut() = visible;
    ui.set_preset_items(slint::ModelRc::new(slint::VecModel::from(labels)));
}

#[cfg(test)]
mod preset_browser_tests {
    use super::*;
    use slint::{ComponentHandle, Model};

    slint::slint! {
        #[edition = "1.19"]
        import { LxCycleBtn } from "crates/lx-ui-slint/ui/lx-controls.slint";
        import { Lx } from "crates/lx-ui-slint/ui/lx-theme.slint";
        export component StepModeProbe inherits Window {
            width: 280px; height: 90px;
            background: #202020;
            in-out property <int> mode: 0;
            out property <string> display: Lx.hover-text;
            Text { x: 10px; y: 5px; width: 260px; height: 25px; text: root.display; color: white; }
            LxCycleBtn {
                x: 10px; y: 40px;
                hover-label: "Step Play Mode";
                hover-value: root.mode == 1 ? "Backward" : root.mode == 2 ? "Pendulum" : "Forward";
                choices: ["→", "←", "↔"];
                inactive-index: -1;
                index <=> root.mode;
                btn-width: 36px; btn-height: 20px;
            }
        }
    }

    #[test]
    fn step_mode_hover_displays_full_names() {
        i_slint_backend_testing::init_no_event_loop();
        let ui = StepModeProbe::new().unwrap();
        ui.show().unwrap();
        ui.window()
            .dispatch_event(slint::platform::WindowEvent::PointerMoved {
                position: slint::LogicalPosition::new(25.0, 50.0),
            });
        for (index, label) in ["Forward", "Backward", "Pendulum"].iter().enumerate() {
            ui.set_mode(index as i32);
            slint::platform::update_timers_and_animations();
            assert_eq!(ui.get_display(), format!("Step Play Mode: {label}"));
        }
    }

    #[test]
    #[ignore = "writes a UI preview to target/step-mode.bmp"]
    fn step_mode_hover_snapshot() {
        slint::platform::set_platform(Box::new(i_slint_backend_testing::TestingBackend::new(
            i_slint_backend_testing::TestingBackendOptions {
                renderer_name: Some("software".into()),
                ..Default::default()
            },
        )))
        .unwrap();
        let ui = StepModeProbe::new().unwrap();
        ui.set_mode(2);
        ui.show().unwrap();
        ui.window()
            .dispatch_event(slint::platform::WindowEvent::PointerMoved {
                position: slint::LogicalPosition::new(25.0, 50.0),
            });
        write_snapshot(ui.window(), "target/step-mode.bmp");
    }

    slint::slint! {
        #[edition = "1.19"]
        import { PresetBrowserPanel } from "ui/preset_browser.slint";
        export component BrowserProbe inherits Window {
            width: 640px; height: 490px;
            in property <[string]> categories: ["Init", "Bass", "Pad"];
            in property <[string]> items: ["Deep Bass\nBass · Tester · Pack/Deep Bass.helmira"];
            in-out property <string> query <=> panel.query;
            in-out property <string> filter-category <=> panel.filter-category;
            in-out property <string> save-category <=> panel.category;
            callback filter-updated();
            callback selected(int);
            panel := PresetBrowserPanel {
                categories: root.categories;
                items: root.items;
                save-name: "My Sound";
                author: "LX Audiolabs";
                folder: "C:/Users/Musician/AppData/Roaming/LX Audiolabs/Helmira/Presets";
                filter-changed => { root.filter-updated(); }
                select(index) => { root.selected(index); }
            }
        }
    }

    fn click(ui: &BrowserProbe, x: f32, y: f32) {
        use slint::platform::{PointerEventButton, WindowEvent};
        let position = slint::LogicalPosition::new(x, y);
        ui.window()
            .dispatch_event(WindowEvent::PointerMoved { position });
        ui.window().dispatch_event(WindowEvent::PointerPressed {
            position,
            button: PointerEventButton::Left,
        });
        ui.window().dispatch_event(WindowEvent::PointerReleased {
            position,
            button: PointerEventButton::Left,
        });
    }

    #[test]
    fn browser_filter_maps_visible_file_and_keeps_save_category_independent() {
        i_slint_backend_testing::init_no_event_loop();
        let ui = AppWindow::new().unwrap();
        let params = HelmiraParams::default();
        let dir = tempfile::tempdir().unwrap();
        let mut patch = preset::parse_native(crate::preset_browser::INIT, &params).unwrap();
        for (name, category) in [("A Pad", "Pad"), ("Z Bass", "Bass")] {
            patch.name = name.into();
            patch.category = category.into();
            let bytes = preset::serialize_native(&patch, &params).unwrap();
            write_user_preset(dir.path(), name, &bytes).unwrap();
        }
        let catalog = Catalog::scan(dir.path(), &params);
        let entries = Rc::new(RefCell::new(Vec::new()));
        ui.set_preset_category("My Category".into());
        ui.set_preset_filter_category("Bass".into());
        ui.set_preset_query("bass".into());
        filter_browser_ui(&ui, &catalog, &entries);
        assert_eq!(ui.get_preset_items().row_count(), 1);
        let (bytes, path) = entries.borrow()[0].read().unwrap();
        assert_eq!(
            preset::parse_native(&bytes, &params).unwrap().name,
            "Z Bass"
        );
        assert_eq!(path.unwrap(), dir.path().join("Z Bass.helmira"));
        assert_eq!(ui.get_preset_category(), "My Category");
        ui.set_preset_query("no match".into());
        filter_browser_ui(&ui, &catalog, &entries);
        assert_eq!(ui.get_preset_items().row_count(), 0);
        assert!(entries.borrow().is_empty());
    }

    #[test]
    fn browser_category_click_and_search_emit_filter_updates() {
        i_slint_backend_testing::init_no_event_loop();
        let ui = BrowserProbe::new().unwrap();
        ui.show().unwrap();
        let updates = Rc::new(Cell::new(0));
        let observed = updates.clone();
        ui.on_filter_updated(move || observed.set(observed.get() + 1));
        // All, Init, then Bass in the category column.
        click(&ui, 40.0, 146.0);
        assert_eq!(ui.get_filter_category(), "Bass");
        assert_eq!(updates.get(), 1);
        assert_eq!(ui.get_save_category(), "");
        click(&ui, 60.0, 57.0);
        ui.window()
            .dispatch_event(slint::platform::WindowEvent::KeyPressed { text: "B".into() });
        ui.window()
            .dispatch_event(slint::platform::WindowEvent::KeyReleased { text: "B".into() });
        assert_eq!(ui.get_query(), "B");
        assert_eq!(updates.get(), 2);
    }

    #[test]
    fn browser_save_category_menu_preserves_custom_text_and_selects_known_category() {
        i_slint_backend_testing::init_no_event_loop();
        let ui = BrowserProbe::new().unwrap();
        ui.set_save_category("Granular".into());
        ui.show().unwrap();
        click(&ui, 100.0, 445.0);
        assert_eq!(ui.get_save_category(), "Granular");
        // Menu opens upward: Init, Bass, Pad. Choose Bass.
        click(&ui, 100.0, 398.0);
        assert_eq!(ui.get_save_category(), "Bass");
        ui.set_save_category("Custom Texture".into());
        click(&ui, 100.0, 445.0);
        assert_eq!(ui.get_save_category(), "Custom Texture");
        ui.window()
            .dispatch_event(slint::platform::WindowEvent::KeyPressed {
                text: slint::platform::Key::Escape.into(),
            });
        assert_eq!(ui.get_save_category(), "Custom Texture");
    }

    #[test]
    #[ignore = "writes a UI preview to target/preset-browser.bmp"]
    fn browser_panel_snapshot() {
        slint::platform::set_platform(Box::new(i_slint_backend_testing::TestingBackend::new(
            i_slint_backend_testing::TestingBackendOptions {
                renderer_name: Some("software".into()),
                ..Default::default()
            },
        )))
        .unwrap();
        let ui = BrowserProbe::new().unwrap();
        ui.set_categories(slint::ModelRc::new(slint::VecModel::from(
            crate::preset_browser::CATEGORIES
                .iter()
                .map(|s| (*s).into())
                .collect::<Vec<_>>(),
        )));
        ui.set_filter_category("Bass".into());
        ui.set_save_category("Bass".into());
        ui.show().unwrap();
        write_snapshot(ui.window(), "target/preset-browser.bmp");
    }

    #[test]
    #[ignore = "writes a UI preview to target/unison-phase.bmp"]
    fn unison_phase_panel_snapshot() {
        slint::platform::set_platform(Box::new(i_slint_backend_testing::TestingBackend::new(
            i_slint_backend_testing::TestingBackendOptions {
                renderer_name: Some("software".into()),
                ..Default::default()
            },
        )))
        .unwrap();
        let ui = AppWindow::new().unwrap();
        ui.set_unison_phase(0.75);
        ui.set_unison_phase_random(1.0);
        ui.set_ui_unison_phase_random(true);
        ui.show().unwrap();
        write_snapshot(ui.window(), "target/unison-phase.bmp");
    }

    fn write_snapshot(window: &slint::Window, path: &str) {
        let pixels = window.take_snapshot().unwrap();
        // Uncompressed 32-bit BMP, bottom-up rows; no extra image dependency.
        let size = 54 + pixels.width() * pixels.height() * 4;
        let mut bytes = Vec::with_capacity(size as usize);
        bytes.extend_from_slice(b"BM");
        bytes.extend_from_slice(&size.to_le_bytes());
        bytes.extend_from_slice(&[0; 4]);
        bytes.extend_from_slice(&54u32.to_le_bytes());
        bytes.extend_from_slice(&40u32.to_le_bytes());
        bytes.extend_from_slice(&(pixels.width() as i32).to_le_bytes());
        bytes.extend_from_slice(&(pixels.height() as i32).to_le_bytes());
        bytes.extend_from_slice(&1u16.to_le_bytes());
        bytes.extend_from_slice(&32u16.to_le_bytes());
        bytes.extend_from_slice(&[0; 24]);
        for row in pixels.as_slice().chunks(pixels.width() as usize).rev() {
            for pixel in row {
                bytes.extend_from_slice(&[pixel.b, pixel.g, pixel.r, 255]);
            }
        }
        std::fs::write(path, bytes).unwrap();
    }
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
    ui.set_preset_menu_open(false);
    *current.borrow_mut() = preset;
    *active_path.borrow_mut() = path;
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

fn show_preset(ui: &AppWindow, preset: &preset::Preset) {
    ui.set_preset_name(preset.name.clone().into());
    ui.set_preset_save_name(preset.name.clone().into());
    ui.set_preset_author(preset.author.clone().into());
    ui.set_preset_category(preset.category.clone().into());
    ui.set_preset_status(preset.name.clone().into());
    ui.set_preset_report(
        format!("{} · {} · {}", preset.name, preset.author, preset.category).into(),
    );
}

fn show_preset_error(ui: &AppWindow, action: &str, error: &str) {
    ui.set_preset_status(format!("{action} fehlgeschlagen").into());
    ui.set_preset_report(format!("{action}: {error}").into());
}

fn apply_preset(ctx: &LxPluginContext<HelmiraParams>, preset: &preset::Preset) {
    ctx.params.legacy_modulation.store(false, Ordering::Relaxed);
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
    author: String,
    category: String,
) -> preset::Preset {
    let mut result = template.clone();
    result.name = name;
    result.author = author;
    result.category = category;
    result.values = ctx
        .params
        .param_infos()
        .into_iter()
        .map(|info| (info.id, ctx.get_param_plain(info.id)))
        .collect();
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

/// Always overwrite same-named user files. Duplicate guard blocked legitimate resaves
/// after factory load (active_path = None) and hid the error inside the dropdown panel.
fn write_user_preset(dir: &std::path::Path, name: &str, bytes: &[u8]) -> Result<PathBuf, String> {
    use std::io::Write;

    std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
    let path = dir.join(format!("{name}.helmira"));
    // Keep the previous patch intact until the complete replacement is ready.
    let mut temporary = tempfile::NamedTempFile::new_in(dir).map_err(|e| e.to_string())?;
    temporary.write_all(bytes).map_err(|e| e.to_string())?;
    temporary.as_file().sync_all().map_err(|e| e.to_string())?;
    temporary.persist(&path).map_err(|e| e.to_string())?;
    Ok(path)
}

#[cfg(test)]
mod preset_save_tests {
    use super::{valid_preset_name, write_user_preset};

    #[test]
    fn write_user_preset_overwrites_existing_file() {
        let dir = std::env::temp_dir().join(format!("helmira-preset-save-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let first = write_user_preset(&dir, "Test Pad", b"{v:1}").unwrap();
        assert_eq!(std::fs::read(&first).unwrap(), b"{v:1}");
        let second = write_user_preset(&dir, "Test Pad", b"{v:2}").unwrap();
        assert_eq!(first, second);
        assert_eq!(std::fs::read(&second).unwrap(), b"{v:2}");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[cfg(windows)]
    #[test]
    fn failed_preset_replacement_preserves_existing_file_and_cleans_temp() {
        use std::os::windows::fs::OpenOptionsExt;

        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("Test Pad.helmira");
        std::fs::write(&path, b"original patch").unwrap();
        // Permit the old in-place write, but prevent replacement while held open.
        let held = std::fs::OpenOptions::new()
            .read(true)
            .share_mode(0x1 | 0x2) // FILE_SHARE_READ | FILE_SHARE_WRITE; no FILE_SHARE_DELETE.
            .open(&path)
            .unwrap();

        let result = write_user_preset(dir.path(), "Test Pad", b"new patch");
        assert_eq!(std::fs::read(&path).unwrap(), b"original patch");
        assert!(result.is_err());
        assert_eq!(std::fs::read_dir(dir.path()).unwrap().count(), 1);
        drop(held);
    }

    #[test]
    fn valid_preset_name_rejects_path_separators() {
        assert!(valid_preset_name("My Pad"));
        assert!(!valid_preset_name(""));
        assert!(!valid_preset_name("a/b"));
        assert!(!valid_preset_name("a\\b"));
        assert!(!valid_preset_name("a:b"));
    }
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
