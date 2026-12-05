// AURA lift contract (later, not this slice).
// Lift only when a second large AURA editor needs the same 1:1 plain map.
// Each plugin keeps its control table: Slint stems, CLAP IDs, alias kinds.
// AURA may own generic bind, sync, and bool/int alias expansion helpers.
// Keep automation_handler(ctx, id) generic and panic on unknown IDs.
// Keep sync_plain's finite guard and 1.0e-4 epsilon unchanged.
// Test each plugin's table against its Params IDs and load-bearing names.
// No AURA source or API changes in this slice.

macro_rules! helmira_controls {
    ($m:ident) => {
        $m! {
        (master, 1, none);
        (mono_floor, 189, none);
        (stereo_width, 206, none);
        (osc1_vol, 6, none);
        (osc1_transpose, 7, none);
        (osc1_tune, 8, none);
        (osc1_wave, 9, none);
        (osc2_vol, 10, none);
        (osc2_transpose, 11, none);
        (osc2_tune, 12, none);
        (osc2_wave, 13, none);
        (sub_vol, 14, none);
        (sub_wave, 15, none);
        (sub_octave, 16, int);
        (sub_shuffle, 185, none);
        (noise_vol, 17, none);
        (noise_color, 190, none);
        (cross_mod, 18, none);
        (unison_phase, 222, none);
        (unison_phase_random, 223, bool);
        (feedback_amt, 19, none);
        (feedback_transpose, 20, none);
        (feedback_tune, 21, none);
        (osc1_uni_voices, 22, none);
        (osc1_uni_detune, 23, none);
        (osc1_harm, 24, bool);
        (osc2_uni_voices, 25, none);
        (osc2_uni_detune, 26, none);
        (osc2_harm, 27, bool);
        (fil_a, 32, none);
        (fil_d, 33, none);
        (fil_s, 34, none);
        (fil_r, 35, none);
        (fil_a_shape, 211, none);
        (fil_d_shape, 212, none);
        (fil_r_shape, 213, none);
        (fil_env_depth, 36, none);
        (amp_a, 2, none);
        (amp_d, 3, none);
        (amp_s, 4, none);
        (amp_r, 5, none);
        (amp_a_shape, 208, none);
        (amp_d_shape, 209, none);
        (amp_r_shape, 210, none);
        (filter_on, 142, bool);
        (cutoff, 143, none);
        (resonance, 144, none);
        (keytrack, 145, none);
        (blend, 146, none);
        (drive, 147, none);
        (filter_tanh, 186, bool);
        (osc1_supersaw_mix, 187, none);
        (osc2_supersaw_mix, 188, none);
        (style, 148, int);
        (filter_engine, 207, int);
        (shelf, 149, int);
        (osc1_spread, 175, none);
        (osc2_spread, 176, none);
        (step_num, 104, none);
        (step_rate, 105, none);
        (step_sync, 106, int);
        (step_tempo, 107, none);
        (step_retrigger, 108, int);
        (step_smooth, 109, none);
        (step_play_mode, 191, int);
        (step_01, 110, none);
        (step_02, 111, none);
        (step_03, 112, none);
        (step_04, 113, none);
        (step_05, 114, none);
        (step_06, 115, none);
        (step_07, 116, none);
        (step_08, 117, none);
        (step_09, 118, none);
        (step_10, 119, none);
        (step_11, 120, none);
        (step_12, 121, none);
        (step_13, 122, none);
        (step_14, 123, none);
        (step_15, 124, none);
        (step_16, 125, none);
        (step_17, 126, none);
        (step_18, 127, none);
        (step_19, 128, none);
        (step_20, 129, none);
        (step_21, 130, none);
        (step_22, 131, none);
        (step_23, 132, none);
        (step_24, 133, none);
        (step_25, 134, none);
        (step_26, 135, none);
        (step_27, 136, none);
        (step_28, 137, none);
        (step_29, 138, none);
        (step_30, 139, none);
        (step_31, 140, none);
        (step_32, 141, none);
        (stutter_on, 150, bool);
        (stutter_freq, 151, none);
        (stutter_sync, 152, int);
        (stutter_tempo, 153, none);
        (stutter_resamp_freq, 154, none);
        (stutter_resamp_sync, 155, int);
        (stutter_resamp_tempo, 156, none);
        (stutter_soft, 157, none);
        (formant_on, 158, bool);
        (formant_x, 159, none);
        (formant_y, 160, none);
        (dist_on, 161, bool);
        (dist_type, 162, int);
        (dist_drive, 163, none);
        (dist_mix, 164, none);
        (delay_on, 165, bool);
        (delay_fb, 166, none);
        (delay_mix, 167, none);
        (delay_freq, 168, none);
        (delay_sync, 169, int);
        (delay_tempo, 170, none);
        (delay_freq_r, 217, none);
        (delay_tempo_r, 218, none);
        (delay_steps_l, 220, none);
        (delay_steps_r, 221, none);
        (delay_spread, 196, none);
        (delay_damp, 197, none);
        (delay_style, 198, bool);
        (reverb_on, 171, bool);
        (reverb_damp, 172, none);
        (reverb_mix, 173, none);
        (reverb_fb, 174, none);
        (reverb_pre_delay, 199, none);
        (reverb_size, 200, none);
        (reverb_width, 219, none);
        (velocity_track, 177, none);
        (polyphony, 201, none);
        (pitch_bend_range, 202, none);
        (portamento, 203, none);
        (portamento_type, 204, none);
        (legato, 205, none);
        (arp_on, 178, bool);
        (arp_freq, 179, none);
        (arp_sync, 180, int);
        (arp_tempo, 181, none);
        (arp_gate, 182, none);
        (arp_octaves, 183, none);
        (arp_pattern, 184, int);
        (arp_latch, 192, bool);
        (mod_a, 28, none);
        (mod_d, 29, none);
        (mod_s, 30, none);
        (mod_r, 31, none);
        (mod_a_shape, 214, none);
        (mod_d_shape, 215, none);
        (mod_r_shape, 216, none);
        (poly_lfo_amp, 37, none);
        (poly_lfo_freq, 38, none);
        (poly_lfo_wave, 39, none);
        (poly_lfo_sync, 40, int);
        (poly_lfo_tempo, 41, none);
        (mono_lfo1_amp, 42, none);
        (mono_lfo1_freq, 43, none);
        (mono_lfo1_wave, 44, none);
        (mono_lfo1_sync, 45, int);
        (mono_lfo1_tempo, 46, none);
        (mono_lfo1_retrigger, 47, int);
        (mono_lfo2_amp, 48, none);
        (mono_lfo2_freq, 49, none);
        (mono_lfo2_wave, 50, none);
        (mono_lfo2_sync, 51, int);
        (mono_lfo2_tempo, 52, none);
        (mono_lfo2_retrigger, 53, int);
        (smooth_rnd_amp, 102, none);
        (smooth_rnd_smooth, 103, none);
        (smooth_rnd_rate, 193, none);
        (smooth_rnd_sync, 194, int);
        (smooth_rnd_tempo, 195, none);
        (route_01_src, 54, none);
        (route_01_dst, 55, none);
        (route_01_amt, 56, none);
        (route_02_src, 57, none);
        (route_02_dst, 58, none);
        (route_02_amt, 59, none);
        (route_03_src, 60, none);
        (route_03_dst, 61, none);
        (route_03_amt, 62, none);
        (route_04_src, 63, none);
        (route_04_dst, 64, none);
        (route_04_amt, 65, none);
        (route_05_src, 66, none);
        (route_05_dst, 67, none);
        (route_05_amt, 68, none);
        (route_06_src, 69, none);
        (route_06_dst, 70, none);
        (route_06_amt, 71, none);
        (route_07_src, 72, none);
        (route_07_dst, 73, none);
        (route_07_amt, 74, none);
        (route_08_src, 75, none);
        (route_08_dst, 76, none);
        (route_08_amt, 77, none);
        (route_09_src, 78, none);
        (route_09_dst, 79, none);
        (route_09_amt, 80, none);
        (route_10_src, 81, none);
        (route_10_dst, 82, none);
        (route_10_amt, 83, none);
        (route_11_src, 84, none);
        (route_11_dst, 85, none);
        (route_11_amt, 86, none);
        (route_12_src, 87, none);
        (route_12_dst, 88, none);
        (route_12_amt, 89, none);
        (route_13_src, 90, none);
        (route_13_dst, 91, none);
        (route_13_amt, 92, none);
        (route_14_src, 93, none);
        (route_14_dst, 94, none);
        (route_14_amt, 95, none);
        (route_15_src, 96, none);
        (route_15_dst, 97, none);
        (route_15_amt, 98, none);
        (route_16_src, 99, none);
        (route_16_dst, 100, none);
        (route_16_amt, 101, none);
        }
    };
}
pub(crate) use helmira_controls;

#[cfg(test)]
macro_rules! collect_id {
    ($(($stem:ident, $id:literal, $alias:ident);)*) => {
        [$($id,)*]
    };
}

#[cfg(test)]
macro_rules! collect_pairs {
    ($(($stem:ident, $id:literal, $alias:ident);)*) => {
        [$((stringify!($stem), $id),)*]
    };
}

#[cfg(test)]
macro_rules! collect_alias_kinds {
    ($(($stem:ident, $id:literal, $alias:ident);)*) => {
        [$((stringify!($stem), stringify!($alias)),)*]
    };
}

#[cfg(test)]
pub(crate) const PLAIN_IDS: &[u32] = &helmira_controls!(collect_id);

#[cfg(test)]
pub(crate) const PLAIN_PAIRS: &[(&str, u32)] = &helmira_controls!(collect_pairs);

#[cfg(test)]
pub(crate) const ALIAS_KINDS: &[(&str, &str)] = &helmira_controls!(collect_alias_kinds);

#[cfg(test)]
mod tests {
    use super::{ALIAS_KINDS, PLAIN_IDS, PLAIN_PAIRS};
    use crate::HelmiraParams;
    use aura::prelude::Params;
    use std::collections::BTreeSet;

    fn table_id(stem: &str) -> Option<u32> {
        PLAIN_PAIRS
            .iter()
            .find(|(name, _)| *name == stem)
            .map(|(_, id)| *id)
    }

    fn table_alias(stem: &str) -> Option<&'static str> {
        ALIAS_KINDS
            .iter()
            .find(|(name, _)| *name == stem)
            .map(|(_, kind)| *kind)
    }

    #[test]
    fn plain_control_ids_match_param_infos() {
        let params = HelmiraParams::default();
        let from_params: BTreeSet<u32> = params.param_infos().into_iter().map(|i| i.id).collect();
        let from_table: BTreeSet<u32> = PLAIN_IDS.iter().copied().collect();
        assert_eq!(
            PLAIN_IDS.len(),
            from_table.len(),
            "duplicate ID in helmira_controls!"
        );
        assert_eq!(from_table, from_params);
        assert_eq!(PLAIN_PAIRS.len(), PLAIN_IDS.len());
    }

    #[test]
    fn load_bearing_stem_id_pairs() {
        // Swapped table IDs still pass set-equality; lock pairs the editor cannot afford wrong.
        assert_eq!(table_id("master"), Some(1));
        assert_eq!(table_id("stereo_width"), Some(206));
        assert_eq!(table_id("mono_floor"), Some(189));
        assert_eq!(table_id("osc1_vol"), Some(6));
        assert_eq!(table_id("filter_on"), Some(142));
        assert_eq!(table_id("cutoff"), Some(143));
        assert_eq!(table_id("resonance"), Some(144));
        assert_eq!(table_id("blend"), Some(146));
        assert_eq!(table_id("drive"), Some(147));
        assert_eq!(table_id("style"), Some(148));
    }

    #[test]
    fn load_bearing_ids_keep_clap_names() {
        let params = HelmiraParams::default();
        let name = |id: u32| {
            params
                .param_infos()
                .into_iter()
                .find(|info| info.id == id)
                .unwrap()
                .name
                .to_string()
        };
        assert_eq!(name(1), "Master");
        assert_eq!(name(6), "Osc 1 Volume");
        assert_eq!(name(142), "Filter On");
        assert_eq!(name(143), "Cutoff");
        assert_eq!(name(146), "Filter Blend");
        assert_eq!(name(147), "Filter Drive");
        assert_eq!(name(148), "Filter Style");
    }

    #[test]
    fn alias_kinds_match_slint_ui_props() {
        // Mirrors ui/main.slint ui_* alias block (not ui_zoom_percent).
        const BOOL_ALIASES: &[&str] = &[
            "filter_on",
            "filter_tanh",
            "formant_on",
            "dist_on",
            "delay_style",
            "delay_on",
            "reverb_on",
            "arp_on",
            "arp_latch",
            "stutter_on",
            "osc1_harm",
            "osc2_harm",
            "unison_phase_random",
        ];
        const INT_ALIASES: &[&str] = &[
            "filter_engine",
            "style",
            "shelf",
            "dist_type",
            "sub_octave",
            "delay_sync",
            "arp_sync",
            "stutter_sync",
            "step_sync",
            "poly_lfo_sync",
            "mono_lfo1_sync",
            "mono_lfo2_sync",
            "stutter_resamp_sync",
            "step_retrigger",
            "step_play_mode",
            "mono_lfo1_retrigger",
            "mono_lfo2_retrigger",
            "arp_pattern",
            "smooth_rnd_sync",
        ];

        let from_table_bool: BTreeSet<&str> = ALIAS_KINDS
            .iter()
            .filter(|(_, kind)| *kind == "bool")
            .map(|(stem, _)| *stem)
            .collect();
        let from_table_int: BTreeSet<&str> = ALIAS_KINDS
            .iter()
            .filter(|(_, kind)| *kind == "int")
            .map(|(stem, _)| *stem)
            .collect();
        let expected_bool: BTreeSet<&str> = BOOL_ALIASES.iter().copied().collect();
        let expected_int: BTreeSet<&str> = INT_ALIASES.iter().copied().collect();

        assert_eq!(from_table_bool, expected_bool);
        assert_eq!(from_table_int, expected_int);
        assert_eq!(table_alias("master"), Some("none"));
        assert_eq!(table_alias("cutoff"), Some("none"));
        assert_eq!(
            ALIAS_KINDS
                .iter()
                .filter(|(_, kind)| *kind != "none" && *kind != "bool" && *kind != "int")
                .count(),
            0,
            "unknown alias kind in helmira_controls!"
        );
    }
}
