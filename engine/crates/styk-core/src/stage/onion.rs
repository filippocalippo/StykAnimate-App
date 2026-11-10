//! Which onion skins the stage asks the frame workers to draw behind the frame on show (`docs/onion-skin.md`): the poses
//! at the keyframes either side of the playhead, far to near, faded by their distance and tinted by their side, with
//! today's defaults (`src/settings.mjs`: opacity 0.14, fade and tint on, `#e76b70` before and `#549de7` after, not on
//! top). Only ticks and looks are decided here: the workers evaluate each ghost and compose it into the picture, so
//! nothing is evaluated on the interface thread.

use crate::engine::Onion;

/// Today's onion look.
pub const OPACITY: f64 = 0.14;
pub const BEFORE: [u8; 3] = [0xe7, 0x6b, 0x70];
pub const AFTER: [u8; 3] = [0x54, 0x9d, 0xe7];

/// The ghosts for the playhead at `tick` among the poses starting at `keys` (ascending): `before` keyframes before the
/// one on show and `after` after it, far to near on each side, the before side first.
pub fn plan(keys: &[u32], tick: f64, before: u32, after: u32) -> Vec<Onion> {
    let tick = tick.floor().max(0.0) as u32;
    // The pose on show is the last key at or before the playhead.
    let at = keys.partition_point(|&key| key <= tick);
    let current = at.checked_sub(1);
    let earlier = &keys[..current.unwrap_or(0)];
    let later = &keys[at..];
    let mut onions = Vec::new();
    let ghost = |key: u32, distance: usize, tint: [u8; 3]| Onion {
        tick: f64::from(key),
        opacity: OPACITY / distance as f64,
        tint: Some(tint),
        on_top: false,
        hidden_uids: Vec::new(),
    };
    let count = (before as usize).min(earlier.len());
    for (index, &key) in earlier[earlier.len() - count..].iter().enumerate() {
        onions.push(ghost(key, count - index, BEFORE));
    }
    let count = (after as usize).min(later.len()).min(crate::frames::ONIONS.saturating_sub(onions.len()));
    for (index, &key) in later[..count].iter().enumerate().rev() {
        onions.push(ghost(key, index + 1, AFTER));
    }
    onions
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ghosts_are_the_neighbouring_keyframes_far_to_near_and_faded_by_distance() {
        let keys = [0, 5, 10, 15, 20];
        // On a hold of the key at 10 (tick 12): two before (0 then 5), one after (15).
        let plan = plan(&keys, 12.0, 2, 1);
        assert_eq!(plan.iter().map(|o| o.tick).collect::<Vec<_>>(), [0.0, 5.0, 15.0]);
        assert_eq!(plan[0].opacity, OPACITY / 2.0);
        assert_eq!(plan[1].opacity, OPACITY);
        assert_eq!(plan[0].tint, Some(BEFORE));
        assert_eq!(plan[2].tint, Some(AFTER));
        // At the ends there is less to show; nothing is invented.
        assert_eq!(plan_ticks(&keys, 0.0, 3, 0), Vec::<f64>::new());
        assert_eq!(plan_ticks(&keys, 20.0, 0, 3), Vec::<f64>::new());
        assert_eq!(plan_ticks(&keys, 20.0, 9, 0), [0.0, 5.0, 10.0, 15.0]);
        assert_eq!(plan_ticks(&keys, 0.0, 0, 2), [10.0, 5.0]);
    }

    fn plan_ticks(keys: &[u32], tick: f64, before: u32, after: u32) -> Vec<f64> {
        plan(keys, tick, before, after).iter().map(|o| o.tick).collect()
    }
}
