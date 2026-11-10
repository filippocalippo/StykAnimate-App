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
    plan_with(keys, tick, u32::MAX, &crate::timeline::Onion { on: true, before, after, ..Default::default() }, &[])
}

/// The ghosts as the onion settings window asks (`onion-controls.mjs`): its strength, Fade (by distance), Tint and each
/// side's colour, Show on top, the sampling (each `step`-th keyframe, or every `step` frames within `total`), and the
/// figures left out of every ghost (`hidden`: those outside the Selected scope). The counts are samples either side.
pub fn plan_with(keys: &[u32], tick: f64, total: u32, settings: &crate::timeline::Onion, hidden: &[u32]) -> Vec<Onion> {
    let tick = tick.floor().max(0.0) as u32;
    let step = settings.step.max(1) as usize;
    let (earlier, later): (Vec<u32>, Vec<u32>) = if settings.every_frame {
        // Output frames: the ticks `step` apart either side of the playhead, inside the animation.
        let back = (1..=settings.before as usize).map_while(|k| tick.checked_sub((k * step) as u32)).collect::<Vec<_>>();
        let ahead = (1..=settings.after as usize).map(|k| tick.saturating_add((k * step) as u32)).take_while(|&t| t < total).collect::<Vec<_>>();
        (back.into_iter().rev().collect(), ahead)
    } else {
        // Keyframes: the pose on show is the last key at or before the playhead; every `step`-th key either side of it.
        let at = keys.partition_point(|&key| key <= tick);
        let current = at.checked_sub(1);
        let earlier = &keys[..current.unwrap_or(0)];
        let later = &keys[at..];
        let back = (1..=settings.before as usize).map_while(|k| earlier.len().checked_sub(k * step).map(|index| earlier[index])).collect::<Vec<_>>();
        let ahead = (1..=settings.after as usize).map_while(|k| later.get(k * step - 1).copied()).collect::<Vec<_>>();
        (back.into_iter().rev().collect(), ahead)
    };
    let strength = f64::from(settings.opacity.min(100)) / 100.0;
    let ghost = |key: u32, distance: usize, tint: [u8; 3]| Onion {
        tick: f64::from(key),
        opacity: if settings.fade { strength / distance as f64 } else { strength },
        tint: settings.tint.then_some(tint),
        on_top: settings.on_top,
        hidden_uids: hidden.to_vec(),
    };
    let mut onions = Vec::new();
    let count = earlier.len();
    for (index, &key) in earlier.iter().enumerate() {
        onions.push(ghost(key, count - index, settings.before_color));
    }
    let count = later.len().min(crate::frames::ONIONS.saturating_sub(onions.len()));
    for (index, &key) in later[..count].iter().enumerate().rev() {
        onions.push(ghost(key, index + 1, settings.after_color));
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

    #[test]
    fn the_onion_settings_window_shapes_the_ghosts() {
        use crate::timeline::Onion as Settings;
        let keys = [0, 5, 10, 15, 20, 25, 30];
        let ticks = |plan: Vec<Onion>| plan.iter().map(|o| o.tick).collect::<Vec<_>>();
        // Every second keyframe either side of the pose on show (15), as `onionRangeTick` samples them: 5 and 25.
        let every_second = Settings { on: true, before: 2, after: 2, step: 2, ..Default::default() };
        assert_eq!(ticks(plan_with(&keys, 15.0, 31, &every_second, &[])), [5.0, 25.0]);
        // Every third output frame, inside the animation's 20 frames.
        let frames = Settings { on: true, before: 2, after: 3, step: 3, every_frame: true, ..Default::default() };
        assert_eq!(ticks(plan_with(&keys, 14.0, 20, &frames, &[])), [8.0, 11.0, 17.0]);
        // Strength without Fade, no tint, on top, the side colours, and the figures outside the scope.
        let look = Settings { on: true, before: 2, after: 1, opacity: 50, fade: false, tint: false, on_top: true, ..Default::default() };
        let plan = plan_with(&keys, 15.0, 31, &look, &[7, 9]);
        assert!(plan.iter().all(|o| o.opacity == 0.5 && o.tint.is_none() && o.on_top && o.hidden_uids == [7, 9]));
        let colours = Settings { on: true, before: 1, after: 1, before_color: [1, 2, 3], after_color: [4, 5, 6], ..Default::default() };
        assert_eq!(plan_with(&keys, 15.0, 31, &colours, &[]).iter().map(|o| o.tint).collect::<Vec<_>>(), [Some([1, 2, 3]), Some([4, 5, 6])]);
    }

    fn plan_ticks(keys: &[u32], tick: f64, before: u32, after: u32) -> Vec<f64> {
        plan(keys, tick, before, after).iter().map(|o| o.tick).collect()
    }
}
