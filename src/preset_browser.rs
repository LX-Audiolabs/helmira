//! Editor-only preset catalog. Disk scans happen on refresh, never while filtering.

use std::path::{Path, PathBuf};

use crate::{HelmiraParams, preset};

pub(crate) const CATEGORIES: &[&str] = &[
    "Init",
    "Bass",
    "Lead",
    "Pad",
    "String",
    "Keys",
    "Pluck",
    "Brass",
    "Arp",
    "Sequence",
    "Percussion",
    "FX",
];
const UNCATEGORIZED: &str = "Ohne Kategorie";
pub(crate) const INIT: &[u8] = include_bytes!("../presets/factory/Init.helmira");

#[derive(Clone)]
pub(crate) struct Entry {
    pub name: String,
    pub author: String,
    pub category: String,
    pub path: Option<PathBuf>,
    source: String,
}

impl Entry {
    pub fn label(&self) -> String {
        format!(
            "{}\n{} · {} · {}",
            self.name, self.category, self.author, self.source
        )
    }

    pub fn read(&self) -> Result<(Vec<u8>, Option<PathBuf>), String> {
        let bytes = match &self.path {
            Some(path) => std::fs::read(path).map_err(|error| error.to_string())?,
            None => INIT.to_vec(),
        };
        Ok((bytes, self.path.clone()))
    }
}

#[derive(Default)]
pub(crate) struct Catalog {
    pub entries: Vec<Entry>,
    pub skipped: usize,
}

impl Catalog {
    pub fn init(params: &HelmiraParams) -> Self {
        let init = preset::parse_native(INIT, params).expect("valid bundled Init");
        Self {
            entries: vec![Entry {
                name: init.name,
                author: init.author,
                category: "Init".into(),
                path: None,
                source: "Intern".into(),
            }],
            skipped: 0,
        }
    }

    pub fn scan(dir: &Path, params: &HelmiraParams) -> Self {
        let mut result = Self::default();
        let mut pending = vec![dir.to_path_buf()];
        while let Some(folder) = pending.pop() {
            let files = match std::fs::read_dir(&folder) {
                Ok(files) => files,
                Err(error) => {
                    if folder != dir || error.kind() != std::io::ErrorKind::NotFound {
                        result.skipped += 1;
                    }
                    continue;
                }
            };
            for file in files {
                let Ok(file) = file else {
                    result.skipped += 1;
                    continue;
                };
                let Ok(metadata) = file.metadata() else {
                    result.skipped += 1;
                    continue;
                };
                if metadata.file_type().is_symlink() {
                    continue;
                }
                #[cfg(windows)]
                {
                    use std::os::windows::fs::MetadataExt;
                    if metadata.file_attributes() & 0x400 != 0 {
                        // FILE_ATTRIBUTE_REPARSE_POINT
                        continue;
                    }
                }
                let path = file.path();
                if metadata.is_dir() {
                    pending.push(path);
                } else if metadata.is_file()
                    && path
                        .extension()
                        .is_some_and(|ext| ext.eq_ignore_ascii_case("helmira"))
                {
                    match std::fs::read(&path)
                        .map_err(|error| error.to_string())
                        .and_then(|bytes| preset::parse_native(&bytes, params))
                    {
                        Ok(preset) => result.entries.push(Entry {
                            name: preset.name,
                            author: preset.author,
                            category: category_name(&preset.category),
                            source: path
                                .strip_prefix(dir)
                                .unwrap_or(&path)
                                .display()
                                .to_string(),
                            path: Some(path),
                        }),
                        Err(_) => result.skipped += 1,
                    }
                }
            }
        }
        result.entries.sort_by_cached_key(|entry| {
            (
                entry.name.to_lowercase(),
                entry.source.to_lowercase(),
                entry.source.clone(),
            )
        });
        result
            .entries
            .insert(0, Self::init(params).entries.remove(0));
        result
    }

    pub fn categories(&self) -> Vec<String> {
        let mut categories: Vec<String> = CATEGORIES.iter().map(|s| (*s).into()).collect();
        let mut custom: Vec<_> = self
            .entries
            .iter()
            .map(|entry| entry.category.clone())
            .filter(|category| !CATEGORIES.contains(&category.as_str()))
            .collect();
        custom.sort_by_key(|s| s.to_lowercase());
        custom.dedup_by(|a, b| a.to_lowercase() == b.to_lowercase());
        categories.extend(custom);
        categories
    }

    pub fn visible(&self, category: &str, query: &str) -> Vec<Entry> {
        let query = query.trim().to_lowercase();
        self.entries
            .iter()
            .filter(|entry| {
                (category.is_empty() || entry.category.to_lowercase() == category.to_lowercase())
                    && entry.name.to_lowercase().contains(&query)
            })
            .cloned()
            .collect()
    }
}

fn category_name(category: &str) -> String {
    let category = category.trim();
    if category.is_empty() {
        UNCATEGORIZED.into()
    } else {
        CATEGORIES
            .iter()
            .find(|known| known.eq_ignore_ascii_case(category))
            .copied()
            .unwrap_or(category)
            .to_string()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn patch(dir: &Path, file: &str, name: &str, category: &str) {
        let path = dir.join(file);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        let bytes = serde_json::to_vec(&serde_json::json!({
            "format": "helmira", "version": 3, "name": name,
            "author": "Tester", "category": category, "parameters": {}
        }))
        .unwrap();
        std::fs::write(path, bytes).unwrap();
    }

    #[test]
    fn preset_catalog_scans_nested_packs_and_filters_metadata_not_folders() {
        let dir = tempfile::tempdir().unwrap();
        patch(dir.path(), "Pad/first.helmira", "Deep Bass", "Bass");
        patch(dir.path(), "Pack/Nested/second.HELMIRA", "Soft Pad", "Pad");
        patch(dir.path(), "third.helmira", "Odd Texture", "Granular");
        patch(dir.path(), "empty.helmira", "Unknown", "  ");
        std::fs::write(dir.path().join("broken.helmira"), b"invalid").unwrap();
        std::fs::write(dir.path().join("ignored.txt"), b"invalid").unwrap();
        let catalog = Catalog::scan(dir.path(), &HelmiraParams::default());
        assert_eq!(catalog.entries.len(), 5); // embedded Init plus four files
        assert_eq!(catalog.skipped, 1);
        let bass = catalog.visible("Bass", "  DEEP  ");
        assert_eq!(bass.len(), 1);
        assert_eq!(bass[0].name, "Deep Bass");
        assert!(catalog.visible("Pad", "deep").is_empty());
        assert_eq!(catalog.visible("", "pad")[0].name, "Soft Pad");
        assert_eq!(catalog.visible("Ohne Kategorie", "")[0].name, "Unknown");
        assert!(catalog.categories().contains(&"Granular".to_string()));
        assert!(catalog.categories().contains(&"String".to_string()));
    }

    #[test]
    fn preset_catalog_missing_folder_has_only_init_and_defaults() {
        let dir = tempfile::tempdir().unwrap();
        let catalog = Catalog::scan(&dir.path().join("missing"), &HelmiraParams::default());
        assert_eq!(catalog.skipped, 0);
        assert_eq!(catalog.visible("Init", "").len(), 1);
        assert_eq!(catalog.entries.len(), 1);
        assert!(catalog.entries[0].path.is_none());
    }

    #[test]
    fn preset_catalog_duplicate_names_keep_paths_and_sort_deterministically() {
        let dir = tempfile::tempdir().unwrap();
        patch(dir.path(), "B/Same.helmira", "Same", "pad");
        patch(dir.path(), "A/Same.helmira", "Same", " Pad ");
        let catalog = Catalog::scan(dir.path(), &HelmiraParams::default());
        let pads = catalog.visible("Pad", "same");
        assert_eq!(pads.len(), 2);
        assert_eq!(pads[0].category, "Pad");
        assert_ne!(pads[0].label(), pads[1].label());
        assert!(pads[0].path.as_ref().unwrap().ends_with("A/Same.helmira"));
        assert_ne!(pads[0].read().unwrap().1, pads[1].read().unwrap().1);
    }

    #[cfg(windows)]
    #[test]
    fn preset_catalog_does_not_follow_directory_junctions() {
        use std::process::Command;
        let dir = tempfile::tempdir().unwrap();
        let outside = tempfile::tempdir().unwrap();
        patch(outside.path(), "outside.helmira", "Outside", "Bass");
        let junction = dir.path().join("linked");
        let status = Command::new("cmd")
            .args(["/C", "mklink", "/J"])
            .arg(&junction)
            .arg(outside.path())
            .output()
            .unwrap();
        assert!(status.status.success());
        let catalog = Catalog::scan(dir.path(), &HelmiraParams::default());
        assert_eq!(catalog.entries.len(), 1);
        std::fs::remove_dir(junction).unwrap();
    }
}
