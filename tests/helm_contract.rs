use std::{collections::BTreeSet, fs, path::Path};

use serde_json::Value;

fn fixture(name: &str) -> Value {
    let path = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures/helm")
        .join(name);
    let bytes = fs::read(&path).unwrap_or_else(|error| panic!("{}: {error}", path.display()));
    serde_json::from_slice(&bytes).unwrap_or_else(|error| panic!("{}: {error}", path.display()))
}

#[test]
fn factory_patches_preserve_metadata_and_routes() {
    for (file, author, name, folder, routes) in [
        ("CM Subsine.helm", "Mikolis", "CM Subsine", "Bass", 0),
        ("SF Formant 1.helm", "SF", "Formant_01", "Formant", 1),
    ] {
        let patch = fixture(file);
        assert_eq!(patch["synth_version"], "0.9.0", "{file}");
        assert_eq!(patch["author"], author, "{file}");
        assert_eq!(patch["patch_name"], name, "{file}");
        assert_eq!(patch["folder_name"], folder, "{file}");
        assert!(
            patch["license"]
                .as_str()
                .is_some_and(|license| license.contains("Creative Commons Attribution 4.0"))
        );
        let settings = patch["settings"].as_object().expect("settings object");
        assert_eq!(settings.len(), 140, "{file}: 139 controls + modulations");
        assert!(
            settings
                .iter()
                .filter(|(key, _)| key.as_str() != "modulations")
                .all(|(_, value)| value.is_number()),
            "{file}: all controls numeric"
        );
        assert_eq!(
            settings["modulations"]
                .as_array()
                .expect("modulations array")
                .len(),
            routes,
            "{file}"
        );
        if file == "SF Formant 1.helm" {
            let route = &settings["modulations"][0];
            assert_eq!(route["source"], "mod_envelope");
            assert_eq!(route["destination"], "formant_y");
            assert_eq!(route["amount"], 0.3866489857806763);
        }
    }
}

#[test]
fn inventory_matches_both_factory_patches() {
    let inventory = fixture("control-names.json");
    let current = inventory["current"].as_array().expect("current names");
    let names: BTreeSet<_> = current
        .iter()
        .map(|name| name.as_str().expect("name"))
        .collect();
    assert_eq!(current.len(), 139);
    assert_eq!(names.len(), current.len(), "duplicate control names");
    for key in [
        "osc_1_waveform",
        "osc_2_waveform",
        "cutoff",
        "volume",
        "step_seq_31",
    ] {
        assert!(names.contains(key), "missing current control: {key}");
    }
    for file in ["CM Subsine.helm", "SF Formant 1.helm"] {
        let patch = fixture(file);
        let patch_names: BTreeSet<_> = patch["settings"]
            .as_object()
            .expect("settings")
            .keys()
            .filter(|key| key.as_str() != "modulations")
            .map(String::as_str)
            .collect();
        assert_eq!(names, patch_names, "{file}: control names differ");
    }
    let legacy = inventory["legacy_only"]
        .as_array()
        .expect("legacy-only names");
    let legacy_names: BTreeSet<_> = legacy
        .iter()
        .map(|name| name.as_str().expect("legacy name"))
        .collect();
    assert_eq!(
        legacy_names,
        BTreeSet::from(["osc_mix", "filter_type", "filter_saturation"])
    );
    assert!(names.is_disjoint(&legacy_names));
    assert_eq!(names.len() + legacy_names.len(), 142);
}
