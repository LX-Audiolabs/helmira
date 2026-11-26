#[cfg(test)]
mod tests {
    use super::*;
    use crate::HelmiraParams;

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
    fn helmira_file_round_trips_factory_init() {
        let params = HelmiraParams::default();
        let original = parse_native(include_bytes!("../presets/factory/Init.helmira"), &params)
            .expect("Init factory");
        let bytes = serialize_native(&original).expect("serialize");
        let restored = parse_native(&bytes, &params).expect("parse native");
        assert_eq!(restored.name, original.name);
        assert_eq!(restored.author, original.author);
        let saved: Value = serde_json::from_slice(&bytes).expect("JSON");
        assert!(saved.get("source_helm").is_none());
        assert!(saved.get("warnings").is_none());
        for (id, value) in &original.values {
            assert!(
                (restored.values[id] - value).abs() < 1.0e-12,
                "parameter {id}"
            );
        }
    }

    #[test]
    fn helmira_file_round_trips_noise_color() {
        let params = HelmiraParams::default();
        let mut preset = parse_native(include_bytes!("../presets/factory/Init.helmira"), &params)
            .expect("Init factory");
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
            &parse_native(include_bytes!("../presets/factory/Init.helmira"), &params)
                .expect("Init factory"),
        )
        .expect("serialize");
        let mut root: Value = serde_json::from_slice(&valid).expect("JSON");
        root["source_helm"] = json!(null);
        assert!(parse_native(&serde_json::to_vec(&root).unwrap(), &params).is_err());

        root.as_object_mut().unwrap().remove("source_helm");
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
    pub legacy_modulation: bool,
    pub name: String,
    pub author: String,
    pub category: String,
    pub license: String,
    pub changes: String,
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

pub(crate) fn serialize_native(preset: &Preset) -> Result<Vec<u8>, String> {
    serde_json::to_vec_pretty(&json!({
        "format": "helmira", "version": 2, "name": preset.name,
        "author": preset.author, "category": preset.category,
        "license": preset.license, "changes": preset.changes,
        "parameters": preset.values,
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
    })
}
