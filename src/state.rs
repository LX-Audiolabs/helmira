use crate::HelmiraParams;
use aura::prelude::*;
use std::sync::atomic::Ordering;

const MAGIC: &[u8; 4] = b"HMIR";

pub(crate) fn save(params: &HelmiraParams) -> Vec<u8> {
    let mut blob = MAGIC.to_vec();
    blob.extend_from_slice(&3_u32.to_le_bytes());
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
                // Older Width sessions saved up to 200%; accept then clamp on restore.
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
    let (payload, legacy, old_route_ranges) = if blob.starts_with(MAGIC) {
        let version = match read_u32(blob, 4) {
            Some(version @ (2 | 3)) => version,
            _ => return false,
        };
        let legacy = match blob.get(8) {
            Some(0) => false,
            Some(1) => true,
            _ => return false,
        };
        (&blob[9..], legacy, version < 3)
    } else {
        (blob, true, true)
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
    if old_route_ranges {
        migrate_route_depths(&staged);
    }
    // Host sessions predating independent delay times used the left rate for both sides.
    let entries = if payload.starts_with(b"AURA") {
        &payload[16..12 + read_u32(payload, 8).expect("validated payload") as usize]
    } else {
        &payload[4..]
    };
    for (right, left) in [(217, 168), (218, 170)] {
        if !entries
            .as_chunks::<12>()
            .0
            .iter()
            .any(|entry| u32::from_le_bytes(entry[..4].try_into().expect("entry length")) == right)
        {
            staged.set_plain(right, staged.get_plain(left).expect("delay parameter"));
        }
    }
    let (ids, plains) = staged.collect_values();
    params.restore_values(&ids.into_iter().zip(plains).collect::<Vec<_>>());
    params.legacy_modulation.store(legacy, Ordering::Relaxed);
    params.snap_smoothers();
    true
}

// Host sessions retain their old contribution. Native presets use current ranges.
// Only the host wrapper versions this conversion, so saving/reloading is idempotent.
fn migrate_route_depths(params: &HelmiraParams) {
    for slot in 0..16 {
        let id = 54 + slot * 3;
        #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
        let destination = params.get_plain(id + 1).expect("route destination").round() as u16;
        let old_scale = match destination {
            2 => 64.0,
            8 | 11 | 12 | 16 | 43 | 44 | 52 | 56 | 59 | 62 | 64 | 70 | 73 | 80 => 1.0,
            9 | 10 => 48.0,
            17 => 128.0,
            42 => 24.0,
            77 => 0.2,
            _ => continue,
        };
        let depth = params.get_plain(id + 2).expect("route depth");
        params.set_plain(
            id + 2,
            depth * old_scale / f64::from(crate::voice::route_scale(destination)),
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn old_host_route_depths_migrate_once_without_changing_contributions() {
        for legacy in [false, true] {
            let source = HelmiraParams::default();
            source.legacy_modulation.store(legacy, Ordering::Relaxed);
            for (dst, old_scale, new_scale) in [
                (2, 64.0, 99.0),
                (9, 48.0, 96.0),
                (17, 128.0, 256.0),
                (64, 1.0, 19.99),
                (77, 0.2, 1.0),
                (80, 1.0, 5.0),
            ] {
                for depth in [-1.0, 0.5, 1.0] {
                    source.set_plain(54, 12.0);
                    source.set_plain(55, f64::from(dst));
                    source.set_plain(56, depth);
                    let mut old = MAGIC.to_vec();
                    old.extend_from_slice(&2_u32.to_le_bytes());
                    old.push(u8::from(legacy));
                    old.extend_from_slice(&encode_state(&source));
                    let restored = HelmiraParams::default();
                    assert!(load(&restored, &old));
                    let migrated = restored.get_plain(56).unwrap();
                    assert!(
                        (migrated * new_scale - depth * old_scale).abs() < 1e-5,
                        "destination {dst}"
                    );
                    let saved = save(&restored);
                    assert!(load(&restored, &saved));
                    assert_eq!(restored.get_plain(56), Some(migrated));
                }
            }
        }
    }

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
    fn delay_right_times_roundtrip_and_old_host_state_follows_left() {
        let params = HelmiraParams::default();
        params.set_plain(217, 3.0);
        params.set_plain(218, 8.0);
        let restored = HelmiraParams::default();
        assert!(load(&restored, &save(&params)));
        assert_eq!(restored.get_plain(217), Some(3.0));
        assert_eq!(restored.get_plain(218), Some(8.0));
        let mut old = 2_u32.to_le_bytes().to_vec();
        for (id, value) in [(168_u32, 4.0_f64), (170, 7.0)] {
            old.extend_from_slice(&id.to_le_bytes());
            old.extend_from_slice(&value.to_le_bytes());
        }
        let mut aura_v2 = b"AURA".to_vec();
        aura_v2.extend_from_slice(&2_u32.to_le_bytes());
        aura_v2.extend_from_slice(&28_u32.to_le_bytes());
        aura_v2.extend_from_slice(&old);
        aura_v2.extend_from_slice(&0_u32.to_le_bytes());
        let mut host_v2 = b"HMIR".to_vec();
        host_v2.extend_from_slice(&2_u32.to_le_bytes());
        host_v2.push(0);
        host_v2.extend_from_slice(&aura_v2);
        for blob in [&old, &aura_v2, &host_v2] {
            assert!(load(&restored, blob));
            assert_eq!(restored.get_plain(217), Some(4.0));
            assert_eq!(restored.get_plain(218), Some(7.0));
        }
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

    #[test]
    fn reverb_width_roundtrips_and_missing_host_value_defaults_to_stereo() {
        let params = HelmiraParams::default();
        params.set_plain(219, 135.0);
        let restored = HelmiraParams::default();
        assert!(load(&restored, &save(&params)));
        assert_eq!(restored.get_plain(219), Some(135.0));
        assert!(load(&restored, &0_u32.to_le_bytes()));
        assert_eq!(restored.get_plain(219), Some(100.0));
    }

    #[test]
    fn delay_steps_host_roundtrip_and_missing_counts_default_to_one() {
        let params = HelmiraParams::default();
        assert_eq!(params.get_plain(220), Some(1.0));
        params.set_plain(220, 3.0);
        params.set_plain(221, 4.0);
        let restored = HelmiraParams::default();
        assert!(load(&restored, &save(&params)));
        assert_eq!(restored.get_plain(220), Some(3.0));
        assert_eq!(restored.get_plain(221), Some(4.0));
        let mut old = 2_u32.to_le_bytes().to_vec();
        for (id, value) in [(170_u32, 9.0_f64), (218, 8.0)] {
            old.extend_from_slice(&id.to_le_bytes());
            old.extend_from_slice(&value.to_le_bytes());
        }
        assert!(load(&restored, &old));
        assert_eq!(restored.get_plain(220), Some(1.0));
        assert_eq!(restored.get_plain(221), Some(1.0));
        assert_eq!(restored.get_plain(218), Some(8.0));
    }

    #[test]
    fn unison_phase_host_roundtrip_and_missing_values_reset_to_zero() {
        let params = HelmiraParams::default();
        params.set_plain(222, 0.75);
        params.set_plain(223, 1.0);
        let restored = HelmiraParams::default();
        assert!(load(&restored, &save(&params)));
        assert_eq!(restored.get_plain(222), Some(0.75));
        assert_eq!(restored.get_plain(223), Some(1.0));
        assert!(load(&restored, &0_u32.to_le_bytes()));
        assert_eq!(restored.get_plain(222), Some(0.0));
        assert_eq!(restored.get_plain(223), Some(0.0));
    }
}
