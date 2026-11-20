use crate::HelmiraParams;
use aura::prelude::*;
use std::sync::atomic::Ordering;

const MAGIC: &[u8; 4] = b"HMIR";

pub(crate) fn save(params: &HelmiraParams) -> Vec<u8> {
    let mut blob = MAGIC.to_vec();
    blob.extend_from_slice(&2_u32.to_le_bytes());
    blob.push(u8::from(params.legacy_modulation.load(Ordering::Relaxed)));
    blob.extend_from_slice(&encode_state(params));
    blob
}

fn read_u32(blob: &[u8], offset: usize) -> Option<u32> {
    Some(u32::from_le_bytes(
        blob.get(offset..offset.checked_add(4)?)?.try_into().ok()?,
    ))
}

fn valid_payload(params: &HelmiraParams, blob: &[u8]) -> bool {
    let payload = if blob.starts_with(b"AURA") {
        if read_u32(blob, 4) != Some(2) {
            return false;
        }
        let Some(len) = read_u32(blob, 8).map(|n| n as usize) else {
            return false;
        };
        let Some(end) = 12_usize.checked_add(len) else {
            return false;
        };
        // Helmira currently has no AURA persist fields.
        if read_u32(blob, end) != Some(0) || end.checked_add(4) != Some(blob.len()) {
            return false;
        }
        let Some(payload) = blob.get(12..end) else {
            return false;
        };
        payload
    } else {
        blob
    };
    let Some(count) = read_u32(payload, 0).map(|n| n as usize) else {
        return false;
    };
    if count.checked_mul(12).and_then(|n| n.checked_add(4)) != Some(payload.len()) {
        return false;
    }
    let infos = params.param_infos();
    let mut seen = std::collections::BTreeSet::new();
    for entry in payload[4..].as_chunks::<12>().0 {
        let id = u32::from_le_bytes(entry[..4].try_into().expect("entry length"));
        let value = f64::from_le_bytes(entry[4..].try_into().expect("entry length"));
        let Some(info) = infos.iter().find(|info| info.id == id) else {
            return false;
        };
        if !seen.insert(id)
            || !value.is_finite()
            || !(match id {
                // Older Width states remain loadable; restore clamps to the new bound.
                206 => 0.0..=200.0,
                _ => info.range.min()..=info.range.max(),
            })
            .contains(&value)
        {
            return false;
        }
    }
    true
}

pub(crate) fn load(params: &HelmiraParams, blob: &[u8]) -> bool {
    let (payload, legacy) = if blob.starts_with(MAGIC) {
        if read_u32(blob, 4) != Some(2) {
            return false;
        }
        let legacy = match blob.get(8) {
            Some(0) => false,
            Some(1) => true,
            _ => return false,
        };
        (&blob[9..], legacy)
    } else {
        (blob, true)
    };
    let staged = HelmiraParams::default();
    if !valid_payload(&staged, payload) {
        return false;
    }
    if legacy {
        staged.restore_values(&crate::preset::legacy_defaults());
    }
    if !decode_state(&staged, payload) {
        return false;
    }
    let (ids, plains) = staged.collect_values();
    params.restore_values(&ids.into_iter().zip(plains).collect::<Vec<_>>());
    params.legacy_modulation.store(legacy, Ordering::Relaxed);
    params.snap_smoothers();
    true
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn state_versions_preserve_plain_audio_values_and_mode() {
        let source = HelmiraParams::default();
        source.set_plain(2, 0.5);
        source.set_plain(38, 0.01);
        for legacy in [false, true] {
            source.legacy_modulation.store(legacy, Ordering::Relaxed);
            let target = HelmiraParams::default();
            assert!(load(&target, &save(&source)));
            assert_eq!(target.get_plain(2), Some(0.5));
            assert_eq!(target.get_plain(38), Some(0.01));
            assert_eq!(target.legacy_modulation.load(Ordering::Relaxed), legacy);
        }
        let target = HelmiraParams::default();
        assert!(load(&target, &encode_state(&source)));
        assert!(target.legacy_modulation.load(Ordering::Relaxed));
        let mut v1 = 2_u32.to_le_bytes().to_vec();
        for (id, plain) in [(2_u32, 0.5_f64), (38, 0.01)] {
            v1.extend_from_slice(&id.to_le_bytes());
            v1.extend_from_slice(&plain.to_le_bytes());
        }
        assert!(load(&target, &v1));
        assert_eq!(target.get_plain(2), Some(0.5));
        assert_eq!(target.get_plain(3), Some(1.5));
    }

    #[test]
    fn previous_width_above_new_limit_loads_at_new_maximum() {
        let mut blob = 1_u32.to_le_bytes().to_vec();
        blob.extend_from_slice(&206_u32.to_le_bytes());
        blob.extend_from_slice(&200.0_f64.to_le_bytes());
        let target = HelmiraParams::default();
        assert!(load(&target, &blob));
        assert_eq!(target.get_plain(206), Some(150.0));
    }

    #[test]
    fn malformed_state_rejects_atomically() {
        let params = HelmiraParams::default();
        let original = save(&params);
        for cut in 0..original.len() {
            assert!(!load(&params, &original[..cut]), "cut {cut}");
            assert_eq!(save(&params), original);
        }
        let mut invalid = original.clone();
        invalid[4] = 99;
        assert!(!load(&params, &invalid));
        let mut invalid = 1_u32.to_le_bytes().to_vec();
        invalid.extend_from_slice(&2_u32.to_le_bytes());
        invalid.extend_from_slice(&f64::NAN.to_le_bytes());
        assert!(!load(&params, &invalid));
        assert_eq!(save(&params), original);
        let mut invalid = original.clone();
        invalid.push(0);
        assert!(!load(&params, &invalid));
    }
}
