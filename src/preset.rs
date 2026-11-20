#[cfg(test)]
mod tests {
    use super::*;
    use crate::HelmiraParams;

    #[test]
    fn helm_time_and_rate_domains_reach_helm_endpoints() {
        let params = HelmiraParams::default();
        let patch = r#"{"synth_version":"0.9.0","settings":{"amp_attack":0.1,"amp_decay":4,"amp_release":0,"poly_lfo_frequency":-7,"mono_lfo_1_frequency":6,"step_frequency":6,"modulations":[]}}"#;
        let imported = parse_helm(patch, &params).unwrap();
        assert!((imported.values[&2] - 0.01).abs() < 1e-12);
        assert_eq!(imported.values[&3], 16.0);
        assert_eq!(imported.values[&5], 0.0);
        assert_eq!(imported.values[&38], 1.0 / 128.0);
        assert_eq!(imported.values[&43], 64.0);
        assert_eq!(imported.values[&105], 64.0);
    }

    #[test]
    fn helm_import_converts_raw_modulation_amounts_to_normalized_routes() {
        let params = HelmiraParams::default();
        let patch = r#"{"synth_version":"0.9.0","settings":{"modulations":[{"source":"mono_lfo_1","destination":"amp_attack","amount":0.4},{"source":"mono_lfo_1","destination":"poly_lfo_frequency","amount":1.3}]}}"#;
        let imported = parse_helm(patch, &params).unwrap();
        assert!((imported.values[&56] - 0.1).abs() < 1e-6);
        assert!((imported.values[&59] - 0.1).abs() < 1e-6);
        assert!(!imported.legacy_modulation);
    }

    #[test]
    fn native_v1_keeps_old_seconds_rates_and_missing_defaults() {
        let params = HelmiraParams::default();
        let mut root: Value =
            serde_json::from_slice(include_bytes!("../presets/factory/Init.helmira")).unwrap();
        root["version"] = json!(1);
        root["parameters"] = json!({"2":0.5,"38":0.01});
        let preset = parse_native(&serde_json::to_vec(&root).unwrap(), &params).unwrap();
        assert_eq!(preset.values[&2], 0.5);
        assert_eq!(preset.values[&3], 1.5);
        assert_eq!(preset.values[&38], 0.01);
        assert_eq!(preset.values[&43], 1.0);
        assert!(preset.legacy_modulation);
        let saved: Value = serde_json::from_slice(&serialize_native(&preset).unwrap()).unwrap();
        assert_eq!(saved["version"], 2);
        assert_eq!(saved["legacy_modulation"], true);
    }

    #[test]
    fn helm_import_keeps_provenance_and_reports_unsupported_controls() {
        let params = HelmiraParams::default();
        let imported = parse_helm(
            include_str!("../tests/fixtures/helm/CM Subsine.helm"),
            &params,
        )
        .expect("valid Helm fixture");
        assert_eq!(imported.name, "CM Subsine");
        assert_eq!(imported.author, "Mikolis");
        assert_eq!(imported.values.get(&9), Some(&0.0));
        assert_eq!(imported.values.get(&202), Some(&2.0));
        assert_eq!(imported.values.get(&201), Some(&1.0));
        assert!(imported.values.contains_key(&203));
        assert!(imported.values.contains_key(&204));
        assert!(imported.values.contains_key(&205));
        assert!(imported.source_helm.is_some());
        assert!(!imported.warnings.iter().any(|w| w.contains("portamento")));
    }

    #[test]
    fn helmira_file_round_trips_values_and_source() {
        let params = HelmiraParams::default();
        let imported = parse_helm(
            include_str!("../tests/fixtures/helm/SF Formant 1.helm"),
            &params,
        )
        .expect("valid Helm fixture");
        let bytes = serialize_native(&imported).expect("serialize");
        let restored = parse_native(&bytes, &params).expect("parse native");
        assert_eq!(restored.name, "Formant_01");
        assert_eq!(restored.author, "SF");
        for (id, value) in &imported.values {
            assert!(
                (restored.values[id] - value).abs() < 1.0e-12,
                "parameter {id}"
            );
        }
        assert_eq!(restored.source_helm, imported.source_helm);
    }

    #[test]
    fn helmira_file_round_trips_noise_color() {
        let params = HelmiraParams::default();
        let mut preset = parse_helm(
            include_str!("../tests/fixtures/helm/CM Subsine.helm"),
            &params,
        )
        .expect("valid Helm fixture");
        preset.values.insert(190, 2.0);
        let bytes = serialize_native(&preset).expect("serialize");
        let restored = parse_native(&bytes, &params).expect("parse native");
        assert_eq!(restored.values.get(&190), Some(&2.0));
    }

    #[test]
    fn invalid_native_file_is_rejected_without_applying_values() {
        let params = HelmiraParams::default();
        assert!(parse_native(br#"{"format":"helmira","version":99}"#, &params).is_err());
        assert_eq!(params.get_plain(1), Some(0.8));
    }

    #[test]
    fn empty_init_uses_declared_defaults_not_live_dirt() {
        let params = HelmiraParams::default();
        params.set_plain(1, 0.1);
        params.set_plain(6, 0.0);
        params.set_plain(142, 1.0);
        let preset = parse_native(include_bytes!("../presets/factory/Init.helmira"), &params)
            .expect("Init factory");
        assert_eq!(preset.values.get(&1), Some(&0.8));
        assert_eq!(preset.values.get(&6), Some(&0.5477225575));
        assert_eq!(preset.values.get(&142), Some(&0.0));
    }

    #[test]
    fn malformed_native_metadata_is_rejected() {
        let params = HelmiraParams::default();
        let valid = serialize_native(
            &parse_helm(
                include_str!("../tests/fixtures/helm/CM Subsine.helm"),
                &params,
            )
            .expect("fixture"),
        )
        .expect("serialize");
        let mut root: Value = serde_json::from_slice(&valid).expect("JSON");
        root["source_helm"] = json!(42);
        assert!(parse_native(&serde_json::to_vec(&root).unwrap(), &params).is_err());

        root["source_helm"] = Value::Null;
        root["warnings"] = json!(["known warning", 42]);
        assert!(parse_native(&serde_json::to_vec(&root).unwrap(), &params).is_err());

        root["warnings"] = json!([]);
        root["author"] = Value::Null;
        assert!(parse_native(&serde_json::to_vec(&root).unwrap(), &params).is_err());
    }

    #[test]
    fn legacy_osc_mix_routes_split_into_two_mixer_routes() {
        let params = HelmiraParams::default();
        let legacy = r#"{"patch_name":"Old Mix","author":"A","osc_mix":0.25,"osc_1_unison_voices":1,"osc_2_unison_voices":1,"modulations":[{"source":"mono_lfo_1","destination":"osc_mix","amount":0.2}]}"#;
        let imported = parse_helm(legacy, &params).expect("legacy import");
        assert_eq!(imported.values.get(&54), Some(&4.0));
        assert_eq!(imported.values.get(&55), Some(&3.0));
        assert_eq!(imported.values.get(&56), Some(&-0.2));
        assert_eq!(imported.values.get(&57), Some(&4.0));
        assert_eq!(imported.values.get(&58), Some(&4.0));
        assert_eq!(imported.values.get(&59), Some(&0.2));
    }

    #[test]
    fn helm_import_maps_keyboard_sources_and_new_destinations() {
        let params = HelmiraParams::default();
        let patch = r#"{"patch_name":"Routing","author":"A","modulations":[{"source":"aftertouch","destination":"formant_y","amount":0.5},{"source":"pitch_wheel","destination":"filter_drive","amount":-0.25}]}"#;
        let imported = parse_helm(patch, &params).expect("valid routing patch");

        assert_eq!(imported.values.get(&54), Some(&10.0));
        assert_eq!(imported.values.get(&55), Some(&48.0));
        assert_eq!(imported.values.get(&56), Some(&0.5));
        assert_eq!(imported.values.get(&57), Some(&13.0));
        assert_eq!(imported.values.get(&58), Some(&15.0));
        assert_eq!(imported.values.get(&59), Some(&(-0.25 / 32.0)));
        assert!(
            !imported
                .warnings
                .iter()
                .any(|warning| warning.contains("Modulation"))
        );
    }
}
// Helmira preset files and explicit Helm JSON import. File I/O stays in the editor.

use std::collections::BTreeMap;

use aura::prelude::*;
use serde_json::{Map, Value, json};

#[derive(Clone)]
pub(crate) struct Preset {
    pub legacy_modulation: bool,
    pub name: String,
    pub author: String,
    pub category: String,
    pub license: String,
    pub changes: String,
    pub values: BTreeMap<u32, f64>,
    pub source_helm: Option<String>,
    pub warnings: Vec<String>,
}

pub(crate) fn legacy_defaults() -> [(u32, f64); 10] {
    [
        (2, 0.109545),
        (3, 1.5),
        (5, 0.3),
        (29, 1.5),
        (31, 1.5),
        (33, 1.5),
        (35, 1.5),
        (38, 1.0),
        (43, 1.0),
        (49, 1.0),
    ]
}

fn defaults(params: &dyn Params) -> BTreeMap<u32, f64> {
    // Always start from declared defaults, never live plains. Empty native
    // factory Init and partial Helm imports would otherwise keep dirt.
    params
        .param_infos()
        .into_iter()
        .map(|info| (info.id, info.default_plain))
        .collect()
}

fn param_id(key: &str, infos: &[ParamInfo]) -> Option<u32> {
    if let Some(step) = key
        .strip_prefix("step_seq_")
        .and_then(|s| s.parse::<u32>().ok())
    {
        return (step < 32).then_some(110 + step);
    }
    let alias = match key {
        "cross_modulation" => Some(18),
        "osc_feedback_amount" => Some(19),
        "osc_feedback_transpose" => Some(20),
        "osc_feedback_tune" => Some(21),
        "osc_1_unison_voices" => Some(22),
        "osc_1_unison_detune" => Some(23),
        "unison_1_harmonize" => Some(24),
        "osc_2_unison_voices" => Some(25),
        "osc_2_unison_detune" => Some(26),
        "unison_2_harmonize" => Some(27),
        "poly_lfo_amplitude" => Some(37),
        "mono_lfo_1_amplitude" => Some(42),
        "mono_lfo_2_amplitude" => Some(48),
        "num_steps" => Some(104),
        "step_frequency" => Some(105),
        "step_sequencer_sync" => Some(106),
        "step_sequencer_tempo" => Some(107),
        "step_sequencer_retrigger" => Some(108),
        "step_smoothing" => Some(109),
        "stutter_resample_frequency" => Some(154),
        "delay_dry_wet" => Some(167),
        "reverb_dry_wet" => Some(173),
        _ => None,
    };
    alias.or_else(|| {
        infos
            .iter()
            .find(|info| {
                let normalized = info.name.to_ascii_lowercase().replace(' ', "_");
                normalized == key
            })
            .map(|info| info.id)
    })
}

fn version_at_most(version: &str, major: u32, minor: u32, patch: u32) -> bool {
    let mut parts = version.split('.').map(|s| s.parse::<u32>().unwrap_or(0));
    (
        parts.next().unwrap_or(0),
        parts.next().unwrap_or(0),
        parts.next().unwrap_or(0),
    ) <= (major, minor, patch)
}

fn get_num(settings: &Map<String, Value>, key: &str) -> Option<f64> {
    settings
        .get(key)
        .and_then(Value::as_f64)
        .filter(|n| n.is_finite())
}

fn set_num(settings: &mut Map<String, Value>, key: &str, value: f64) {
    settings.insert(key.into(), json!(value));
}

fn migrate_helm(settings: &mut Map<String, Value>, version: &str, warnings: &mut Vec<String>) {
    if version_at_most(version, 0, 5, 0)
        && let Some(mix) = get_num(settings, "osc_mix")
    {
        set_num(settings, "osc_1_volume", (1.0 - mix.clamp(0.0, 1.0)).sqrt());
        set_num(settings, "osc_2_volume", mix.clamp(0.0, 1.0).sqrt());
        settings.remove("osc_mix");
    }
    if version_at_most(version, 0, 7, 2) && get_num(settings, "stutter_on").unwrap_or(0.0) > 0.0 {
        set_num(settings, "stutter_resample_sync", 0.0);
        set_num(settings, "stutter_sync", 0.0);
    }
    if version_at_most(version, 0, 8, 6) {
        for osc in 1..=2 {
            let volume_key = format!("osc_{osc}_volume");
            let voices_key = format!("osc_{osc}_unison_voices");
            if let Some(old) = get_num(settings, &volume_key) {
                let voices = get_num(settings, &voices_key).unwrap_or(1.0).max(1.0);
                let ratio = (voices + 1.0) * 0.5;
                set_num(
                    settings,
                    &volume_key,
                    (old * old * (0.5 / ratio).sqrt()).sqrt(),
                );
            }
        }
        if let Some(sub) = get_num(settings, "sub_volume") {
            set_num(
                settings,
                "sub_volume",
                sub * std::f64::consts::FRAC_1_SQRT_2,
            );
        }
        if version_at_most(version, 0, 5, 0) {
            set_num(settings, "sub_octave", 1.0);
            if let (Some(cutoff), Some(keytrack)) =
                (get_num(settings, "cutoff"), get_num(settings, "keytrack"))
            {
                set_num(settings, "cutoff", cutoff - keytrack * 12.0);
            }
        }
        if let Some(filter_type) = get_num(settings, "filter_type") {
            if filter_type >= 6.0 {
                set_num(settings, "filter_on", 0.0);
            } else if filter_type >= 3.0 {
                set_num(settings, "filter_on", 1.0);
                set_num(settings, "filter_style", 2.0);
                set_num(
                    settings,
                    "filter_shelf",
                    if filter_type >= 5.0 {
                        1.0
                    } else if filter_type >= 4.0 {
                        2.0
                    } else {
                        0.0
                    },
                );
            } else {
                set_num(settings, "filter_on", 1.0);
                set_num(settings, "filter_style", 0.0);
                if filter_type >= 1.0 {
                    set_num(
                        settings,
                        "filter_blend",
                        if filter_type >= 2.0 { 1.0 } else { 2.0 },
                    );
                }
            }
            if let Some(saturation) = get_num(settings, "filter_saturation") {
                set_num(settings, "distortion_on", 1.0);
                set_num(settings, "distortion_type", 0.0);
                set_num(settings, "distortion_mix", 1.0);
                set_num(
                    settings,
                    "distortion_drive",
                    saturation + if filter_type >= 6.0 { 0.0 } else { 12.0 },
                );
                if filter_type < 6.0 {
                    set_num(settings, "filter_drive", -12.0);
                }
            }
        }
        let mut volume = get_num(settings, "volume").unwrap_or(std::f64::consts::FRAC_1_SQRT_2);
        for wet_key in ["delay_dry_wet", "reverb_dry_wet"] {
            let on_key = if wet_key == "delay_dry_wet" {
                "delay_on"
            } else {
                "reverb_on"
            };
            if get_num(settings, on_key).unwrap_or(0.0) > 0.0
                && let Some(wet) = get_num(settings, wet_key).filter(|w| *w > 0.0 && *w < 1.0)
            {
                let ratio = wet / (1.0 - wet);
                let new_wet = 1.0 - 1.0 / (1.0 + ratio * ratio);
                set_num(settings, wet_key, new_wet);
                volume *= (wet / new_wet.sqrt()).sqrt();
            }
        }
        set_num(settings, "volume", volume);
        if let Some(bpm) = get_num(settings, "beats_per_minute") {
            set_num(settings, "beats_per_minute", bpm / 60.0);
        }
        warnings.push(format!(
            "Helm-Version {version}: historische Werte nach Helm-Migration angepasst"
        ));
    }
}

pub(crate) fn parse_helm(text: &str, params: &dyn Params) -> Result<Preset, String> {
    let source_helm: Value = serde_json::from_str(text).map_err(|e| e.to_string())?;
    let root = source_helm
        .as_object()
        .ok_or("Helm-Preset muss ein JSON-Objekt sein")?;
    let version = root
        .get("synth_version")
        .and_then(Value::as_str)
        .unwrap_or("0.4.1");
    let mut settings = if version_at_most(version, 0, 4, 1) {
        root.clone()
    } else {
        root.get("settings")
            .and_then(Value::as_object)
            .ok_or("Helm settings fehlen")?
            .clone()
    };
    let mut warnings = Vec::new();
    migrate_helm(&mut settings, version, &mut warnings);
    let infos = params.param_infos();
    let mut values = defaults(params);
    let mut mapped = 0;
    for (key, raw) in &settings {
        if key == "modulations"
            || key == "synth_version"
            || key == "patch_name"
            || key == "folder_name"
            || key == "author"
            || key == "license"
            || key == "volume"
        {
            continue;
        }
        let Some(id) = param_id(key, &infos) else {
            warnings.push(format!("Helm-Control nicht übernommen: {key}"));
            continue;
        };
        let Some(mut value) = raw.as_f64().filter(|n| n.is_finite()) else {
            return Err(format!("Ungültiger Helm-Wert: {key}"));
        };
        if matches!(id, 38 | 43 | 49 | 105) {
            value = 2.0_f64.powf(value);
        }
        if matches!(id, 2 | 3 | 5 | 28 | 29 | 31 | 32 | 33 | 35) {
            value = value.clamp(0.0, 4.0).powi(2);
        }
        let info = infos
            .iter()
            .find(|info| info.id == id)
            .ok_or(format!("Unbekannte Parameter-ID {id}"))?;
        let clamped = value.clamp(info.range.min(), info.range.max());
        if clamped != value {
            warnings.push(format!("{key}: {value} auf {clamped} begrenzt"));
        }
        values.insert(id, clamped);
        mapped += 1;
    }
    if let Some(volume) = get_num(&settings, "volume") {
        let master = (volume * volume).clamp(0.0, 1.0);
        values.insert(1, master);
        if volume * volume > 1.0 {
            warnings.push("Helm volume über Helmiras Master-Maximum begrenzt".into());
        }
    }
    let mods = settings
        .get("modulations")
        .and_then(Value::as_array)
        .ok_or("Helm modulations fehlen oder sind ungültig")?;
    let mut migrated_routes = Vec::with_capacity(mods.len());
    for route in mods {
        let object = route.as_object().ok_or("Ungültige Helm-Modulationsroute")?;
        let destination = object
            .get("destination")
            .and_then(Value::as_str)
            .ok_or("Modulationsziel fehlt")?;
        if version_at_most(version, 0, 5, 0) && destination == "osc_mix" {
            let amount = object
                .get("amount")
                .and_then(Value::as_f64)
                .filter(|n| n.is_finite())
                .ok_or("Modulationsbetrag ungültig")?;
            for (target, sign) in [("osc_1_volume", -1.0), ("osc_2_volume", 1.0)] {
                let mut split = object.clone();
                split.insert("destination".into(), json!(target));
                split.insert("amount".into(), json!(amount * sign));
                migrated_routes.push(Value::Object(split));
            }
        } else if version_at_most(version, 0, 8, 6) && destination == "filter_saturation" {
            let mut renamed = object.clone();
            renamed.insert("destination".into(), json!("distortion_drive"));
            migrated_routes.push(Value::Object(renamed));
        } else {
            migrated_routes.push(route.clone());
        }
    }
    let mut slot = 0;
    for route in &migrated_routes {
        let route = route.as_object().ok_or("Ungültige Helm-Modulationsroute")?;
        let src = route
            .get("source")
            .and_then(Value::as_str)
            .ok_or("Modulationsquelle fehlt")?;
        let dst = route
            .get("destination")
            .and_then(Value::as_str)
            .ok_or("Modulationsziel fehlt")?;
        let amount = route
            .get("amount")
            .and_then(Value::as_f64)
            .filter(|n| n.is_finite())
            .ok_or("Modulationsbetrag ungültig")?;
        let source = match src {
            "amp_envelope" => Some(0),
            "mod_envelope" => Some(1),
            "fil_envelope" => Some(2),
            "poly_lfo" => Some(3),
            "mono_lfo_1" => Some(4),
            "mono_lfo_2" => Some(5),
            "random" => Some(6),
            "smooth_random" => Some(7),
            "step_sequencer" => Some(8),
            "velocity" => Some(9),
            "aftertouch" => Some(10),
            "note" => Some(11),
            "mod_wheel" => Some(12),
            "pitch_wheel" => Some(13),
            _ => None,
        };
        let destination = match dst {
            "pitch" => Some(0),
            "amp" => Some(1),
            "cutoff" | "fil_cutoff" => Some(2),
            "osc_1_volume" | "osc1_volume" => Some(3),
            "osc_2_volume" | "osc2_volume" => Some(4),
            "sub_volume" => Some(5),
            "noise_volume" => Some(6),
            "cross_modulation" | "cross_mod" => Some(7),
            "osc_feedback_amount" | "feedback" => Some(8),
            "osc_1_transpose" | "osc1_transpose" => Some(9),
            "osc_2_transpose" | "osc2_transpose" => Some(10),
            "osc_1_tune" | "osc1_tune" => Some(11),
            "osc_2_tune" | "osc2_tune" => Some(12),
            "resonance" => Some(13),
            "filter_blend" => Some(14),
            "filter_drive" => Some(15),
            "keytrack" => Some(16),
            "fil_env_depth" => Some(17),
            "amp_attack" => Some(18),
            "amp_decay" => Some(19),
            "amp_sustain" => Some(20),
            "amp_release" => Some(21),
            "mod_attack" => Some(22),
            "mod_decay" => Some(23),
            "mod_sustain" => Some(24),
            "mod_release" => Some(25),
            "fil_attack" => Some(26),
            "fil_decay" => Some(27),
            "fil_sustain" => Some(28),
            "fil_release" => Some(29),
            "osc_1_waveform" | "osc1_waveform" => Some(30),
            "osc_2_waveform" | "osc2_waveform" => Some(31),
            "sub_waveform" => Some(32),
            "sub_shuffle" => Some(33),
            "osc_1_unison_voices" | "osc1_uni_voices" => Some(34),
            "osc_1_unison_detune" | "osc1_uni_detune" => Some(35),
            "osc_2_unison_voices" | "osc2_uni_voices" => Some(36),
            "osc_2_unison_detune" | "osc2_uni_detune" => Some(37),
            "osc_1_unison_spread" | "osc1_spread" => Some(38),
            "osc_2_unison_spread" | "osc2_spread" => Some(39),
            "osc_1_supersaw_mix" | "osc1_supersaw_mix" => Some(40),
            "osc_2_supersaw_mix" | "osc2_supersaw_mix" => Some(41),
            "osc_feedback_transpose" | "feedback_transpose" => Some(42),
            "osc_feedback_tune" | "feedback_tune" => Some(43),
            "poly_lfo_amp" => Some(44),
            "poly_lfo_freq" | "poly_lfo_frequency" => Some(45),
            "poly_lfo_wave" => Some(46),
            "formant_x" => Some(47),
            "formant_y" => Some(48),
            "stutter_frequency" => Some(49),
            "stutter_resample_frequency" => Some(50),
            "stutter_softness" => Some(51),
            "velocity_track" => Some(52),
            "pitch_bend_range" => Some(53),
            "portamento" => Some(54),
            "master" | "volume" => Some(55),
            "mono_lfo_1_amp" | "mono_lfo1_amp" => Some(56),
            "mono_lfo_1_freq" | "mono_lfo1_freq" | "mono_lfo_1_frequency" => Some(57),
            "mono_lfo_1_wave" | "mono_lfo1_wave" => Some(58),
            "mono_lfo_2_amp" | "mono_lfo2_amp" => Some(59),
            "mono_lfo_2_freq" | "mono_lfo2_freq" | "mono_lfo_2_frequency" => Some(60),
            "mono_lfo_2_wave" | "mono_lfo2_wave" => Some(61),
            "smooth_random_amp" | "smooth_rnd_amp" => Some(62),
            "smooth_random_smooth" | "smooth_rnd_smooth" => Some(63),
            "smooth_random_rate" | "smooth_rnd_rate" => Some(64),
            "step_frequency" => Some(65),
            "step_smoothing" => Some(66),
            "num_steps" | "step_num_steps" => Some(67),
            "distortion_drive" => Some(68),
            "distortion_mix" => Some(69),
            "delay_feedback" => Some(70),
            "delay_mix" => Some(71),
            "delay_frequency" => Some(72),
            "delay_spread" => Some(73),
            "delay_damp" => Some(74),
            "reverb_damping" => Some(75),
            "reverb_mix" => Some(76),
            "reverb_time" | "reverb_feedback" => Some(77),
            "reverb_pre_delay" => Some(78),
            "reverb_size" => Some(79),
            "arp_frequency" => Some(80),
            "arp_gate" => Some(81),
            "arp_octaves" => Some(82),
            "arp_pattern" => Some(83),
            "noise_color" => Some(84),
            "mono_floor" => Some(85),
            _ => None,
        };
        if let (Some(source), Some(destination)) = (source, destination)
            && slot < 16
        {
            let id = 54 + slot * 3;
            values.insert(id, f64::from(source));
            values.insert(id + 1, f64::from(destination));
            let normalized = amount / f64::from(crate::voice::route_scale(destination));
            if !(-1.0..=1.0).contains(&normalized) {
                warnings.push(format!(
                    "Helm-Modulationsbetrag begrenzt: {src} → {dst} ({amount})"
                ));
            }
            values.insert(id + 2, normalized.clamp(-1.0, 1.0));
            slot += 1;
            continue;
        }
        warnings.push(format!(
            "Helm-Modulation nicht übernommen: {src} → {dst} ({amount})"
        ));
    }
    warnings.push(format!(
        "{mapped} Helm-Controls übernommen; Klangabweichungen möglich"
    ));
    Ok(Preset {
        legacy_modulation: false,
        name: root
            .get("patch_name")
            .and_then(Value::as_str)
            .unwrap_or("Imported Helm Patch")
            .into(),
        author: root
            .get("author")
            .and_then(Value::as_str)
            .unwrap_or("Unknown")
            .into(),
        category: root
            .get("folder_name")
            .and_then(Value::as_str)
            .unwrap_or("")
            .into(),
        license: root
            .get("license")
            .and_then(Value::as_str)
            .unwrap_or("")
            .into(),
        changes: "Aus Helm importiert; Parameter und Routen für Helmira übersetzt".into(),
        values,
        source_helm: Some(text.to_owned()),
        warnings,
    })
}

pub(crate) fn serialize_native(preset: &Preset) -> Result<Vec<u8>, String> {
    serde_json::to_vec_pretty(&json!({
        "format": "helmira", "version": 2, "name": preset.name,
        "author": preset.author, "category": preset.category,
        "license": preset.license, "changes": preset.changes,
        "parameters": preset.values, "source_helm": preset.source_helm,
        "warnings": preset.warnings,
        "legacy_modulation": preset.legacy_modulation,
    }))
    .map_err(|e| e.to_string())
}

pub(crate) fn parse_native(bytes: &[u8], params: &dyn Params) -> Result<Preset, String> {
    let root: Value = serde_json::from_slice(bytes).map_err(|e| e.to_string())?;
    let root = root
        .as_object()
        .ok_or("Helmira-Preset muss ein JSON-Objekt sein")?;
    if root.get("format").and_then(Value::as_str) != Some("helmira")
        || !matches!(root.get("version").and_then(Value::as_u64), Some(1 | 2))
    {
        return Err("Unbekannte Helmira-Preset-Version".into());
    }
    for key in root.keys() {
        if ![
            "format",
            "version",
            "name",
            "author",
            "category",
            "license",
            "changes",
            "parameters",
            "source_helm",
            "warnings",
            "legacy_modulation",
        ]
        .contains(&key.as_str())
        {
            return Err(format!("Unbekanntes Helmira-Feld: {key}"));
        }
    }
    let mut values = defaults(params);
    // v1 stores seconds/Hz already; preserve even omitted v1 defaults.
    if root.get("version").and_then(Value::as_u64) == Some(1) {
        values.extend(legacy_defaults());
    }
    let infos = params.param_infos();
    let saved = root
        .get("parameters")
        .and_then(Value::as_object)
        .ok_or("Parameter fehlen")?;
    for (key, raw) in saved {
        let id = key
            .parse::<u32>()
            .map_err(|_| format!("Ungültige Parameter-ID {key}"))?;
        let info = infos
            .iter()
            .find(|info| info.id == id)
            .ok_or(format!("Unbekannte Parameter-ID {id}"))?;
        let value = raw
            .as_f64()
            .filter(|n| n.is_finite())
            .ok_or(format!("Ungültiger Wert für ID {id}"))?;
        if !(info.range.min()..=info.range.max()).contains(&value) {
            return Err(format!("Wert außerhalb des Bereichs für ID {id}"));
        }
        values.insert(id, value);
    }
    let string = |key: &str| -> Result<String, String> {
        root.get(key)
            .and_then(Value::as_str)
            .map(str::to_owned)
            .ok_or_else(|| format!("Ungültiges oder fehlendes Feld {key}"))
    };
    let name = string("name")?;
    if name.trim().is_empty() {
        return Err("Presetname darf nicht leer sein".into());
    }
    let author = string("author")?;
    let category = string("category")?;
    let license = string("license")?;
    let changes = string("changes")?;
    let warnings = root
        .get("warnings")
        .and_then(Value::as_array)
        .ok_or("Ungültiges oder fehlendes Feld warnings")?
        .iter()
        .map(|value| {
            value
                .as_str()
                .map(str::to_owned)
                .ok_or("warnings muss nur Texte enthalten")
        })
        .collect::<Result<Vec<_>, _>>()?;
    let source_helm = match root.get("source_helm") {
        Some(Value::Null) => None,
        Some(Value::String(text)) => Some(text.clone()),
        _ => return Err("source_helm muss Text oder null sein".into()),
    };
    Ok(Preset {
        legacy_modulation: if root.get("version").and_then(Value::as_u64) == Some(1) {
            true
        } else {
            root.get("legacy_modulation")
                .and_then(Value::as_bool)
                .ok_or("legacy_modulation fehlt oder ungültig")?
        },
        name,
        author,
        category,
        license,
        changes,
        values,
        source_helm,
        warnings,
    })
}
