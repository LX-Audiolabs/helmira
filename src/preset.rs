#[cfg(test)]
mod tests {
    use super::*;
    use crate::HelmiraParams;

    #[test]
    fn unison_phase_roundtrips_native_v3_with_zero_defaults() {
        let params = HelmiraParams::default();
        let mut preset =
            parse_native(include_bytes!("../presets/factory/Init.helmira"), &params).unwrap();
        assert_eq!(preset.values.get(&222), Some(&0.0));
        assert_eq!(preset.values.get(&223), Some(&0.0));
        preset.values.insert(222, 0.75);
        preset.values.insert(223, 1.0);
        let restored = parse_native(&serialize_native(&preset, &params).unwrap(), &params).unwrap();
        assert_eq!(restored.values[&222], 0.75);
        assert_eq!(restored.values[&223], 1.0);
    }

    #[test]
    fn native_v3_rejects_older_versions() {
        let params = HelmiraParams::default();
        let mut root: Value =
            serde_json::from_slice(include_bytes!("../presets/factory/Init.helmira")).unwrap();
        root["version"] = json!(2);
        assert!(parse_native(&serde_json::to_vec(&root).unwrap(), &params).is_err());
        root["version"] = json!(1);
        assert!(parse_native(&serde_json::to_vec(&root).unwrap(), &params).is_err());
    }

    #[test]
    fn helmira_file_round_trips_factory_init() {
        let params = HelmiraParams::default();
        let original = parse_native(include_bytes!("../presets/factory/Init.helmira"), &params)
            .expect("Init factory");
        let bytes = serialize_native(&original, &params).expect("serialize");
        let restored = parse_native(&bytes, &params).expect("parse native");
        assert_eq!(restored.name, original.name);
        assert_eq!(restored.author, original.author);
        assert_eq!(restored.category, original.category);
        let saved: Value = serde_json::from_slice(&bytes).expect("JSON");
        assert_eq!(saved["version"], 3);
        assert!(saved.get("license").is_none());
        assert!(saved.get("changes").is_none());
        assert!(saved.get("legacy_modulation").is_none());
        assert_eq!(saved["parameters"], json!({}));
        for (id, value) in &original.values {
            assert!(
                (restored.values[id] - value).abs() < 1.0e-12,
                "parameter {id}"
            );
        }
    }

    #[test]
    fn serialize_omits_default_parameter_values() {
        let params = HelmiraParams::default();
        let mut preset = parse_native(include_bytes!("../presets/factory/Init.helmira"), &params)
            .expect("Init factory");
        preset.values.insert(190, 2.0);
        let bytes = serialize_native(&preset, &params).expect("serialize");
        let saved: Value = serde_json::from_slice(&bytes).expect("JSON");
        let parameters = saved["parameters"].as_object().expect("parameters");
        assert_eq!(parameters.get("190"), Some(&json!(2.0)));
        assert_eq!(parameters.len(), 1);
        let restored = parse_native(&bytes, &params).expect("parse native");
        assert_eq!(restored.values.get(&190), Some(&2.0));
        assert_eq!(restored.values.get(&1), Some(&0.8));
    }

    #[test]
    fn independent_delay_times_roundtrip_native_v3() {
        let params = HelmiraParams::default();
        let mut preset = parse_native(include_bytes!("../presets/factory/Init.helmira"), &params)
            .expect("Init factory");
        for (id, value) in [(168, 4.0), (170, 9.0), (217, 3.0), (218, 8.0)] {
            preset.values.insert(id, value);
        }
        let bytes = serialize_native(&preset, &params).unwrap();
        let restored = parse_native(&bytes, &params).unwrap();
        for id in [168, 170, 217, 218] {
            assert_eq!(restored.values[&id], preset.values[&id]);
        }
    }

    #[test]
    fn reverb_width_roundtrips_native_v3() {
        let params = HelmiraParams::default();
        let mut preset =
            parse_native(include_bytes!("../presets/factory/Init.helmira"), &params).unwrap();
        assert_eq!(preset.values.get(&219), Some(&100.0));
        preset.values.insert(219, 135.0);
        let restored = parse_native(&serialize_native(&preset, &params).unwrap(), &params).unwrap();
        assert_eq!(restored.values.get(&219), Some(&135.0));
    }

    #[test]
    fn delay_steps_roundtrip_native_v3_and_missing_counts_default_to_one() {
        let params = HelmiraParams::default();
        let mut preset =
            parse_native(include_bytes!("../presets/factory/Init.helmira"), &params).unwrap();
        assert_eq!(preset.values.get(&220), Some(&1.0));
        assert_eq!(preset.values.get(&221), Some(&1.0));
        preset.values.insert(220, 3.0);
        preset.values.insert(221, 4.0);
        let restored = parse_native(&serialize_native(&preset, &params).unwrap(), &params).unwrap();
        assert_eq!(restored.values[&220], 3.0);
        assert_eq!(restored.values[&221], 4.0);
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
            &parse_native(include_bytes!("../presets/factory/Init.helmira"), &params)
                .expect("Init factory"),
            &params,
        )
        .expect("serialize");
        let mut root: Value = serde_json::from_slice(&valid).expect("JSON");
        root["license"] = json!("GPL");
        assert!(parse_native(&serde_json::to_vec(&root).unwrap(), &params).is_err());

        root.as_object_mut().unwrap().remove("license");
        root["author"] = Value::Null;
        assert!(parse_native(&serde_json::to_vec(&root).unwrap(), &params).is_err());
    }
}
// Helmira `.helmira` files. File I/O stays in the editor.

use std::collections::BTreeMap;

use aura::prelude::*;
use serde_json::{Value, json};

#[derive(Clone)]
pub(crate) struct Preset {
    pub name: String,
    pub author: String,
    pub category: String,
    pub values: BTreeMap<u32, f64>,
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
    // factory Init would otherwise keep dirt.
    params
        .param_infos()
        .into_iter()
        .map(|info| (info.id, info.default_plain))
        .collect()
}

pub(crate) fn serialize_native(preset: &Preset, params: &dyn Params) -> Result<Vec<u8>, String> {
    let defaults = defaults(params);
    let parameters: BTreeMap<String, f64> = preset
        .values
        .iter()
        .filter(|(id, value)| defaults.get(id).is_none_or(|default| *default != **value))
        .map(|(id, value)| (id.to_string(), *value))
        .collect();
    serde_json::to_vec_pretty(&json!({
        "format": "helmira",
        "version": 3,
        "name": preset.name,
        "author": preset.author,
        "category": preset.category,
        "parameters": parameters,
    }))
    .map_err(|e| e.to_string())
}

pub(crate) fn parse_native(bytes: &[u8], params: &dyn Params) -> Result<Preset, String> {
    let root: Value = serde_json::from_slice(bytes).map_err(|e| e.to_string())?;
    let root = root
        .as_object()
        .ok_or("Helmira-Preset muss ein JSON-Objekt sein")?;
    if root.get("format").and_then(Value::as_str) != Some("helmira")
        || root.get("version").and_then(Value::as_u64) != Some(3)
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
            "parameters",
        ]
        .contains(&key.as_str())
        {
            return Err(format!("Unbekanntes Helmira-Feld: {key}"));
        }
    }
    let mut values = defaults(params);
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
    Ok(Preset {
        name,
        author,
        category,
        values,
    })
}
