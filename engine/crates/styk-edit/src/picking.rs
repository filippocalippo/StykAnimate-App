//! Engine-side canvas handle projection, handle picking, segment-body picking, and marquee selection
//! backed by [`styk_eval::picking`] against the session's already-built [`crate::shown::ShownScene`].
//!
//! Running these queries inside Rust avoids crossing the WASM boundary with full geometry packets or
//! hydrating thousands of JavaScript segment objects on dense scenes.

use std::collections::HashSet;

use styk_doc::Value;
use styk_eval::picking::{
    Action, Handle, HandleOptions, Kind, PickOptions, Projection, Rect, SegmentPickOptions,
    SpatialMode,
};

use crate::{EditError, Editor};

fn u32_set(args: &Value, key: &str) -> Option<HashSet<u32>> {
    let elements = args.get(key).and_then(Value::elements)?;
    let mut set = HashSet::with_capacity(elements.len());
    for value in elements {
        if let Some(n) = value.as_f64().filter(|n| n.is_finite() && *n >= 0.0) {
            set.insert(n as u32);
        }
    }
    Some(set)
}

fn opt_u32(args: &Value, key: &str) -> Option<u32> {
    args.get(key)
        .and_then(Value::as_f64)
        .filter(|n| n.is_finite() && *n >= 0.0)
        .map(|n| n as u32)
}

fn opt_f64(args: &Value, key: &str) -> Option<f64> {
    args.get(key).and_then(Value::as_f64)
}

fn flag(args: &Value, key: &str, default: bool) -> bool {
    match args.get(key) {
        Some(value) if !value.is_null() => value.truthy(),
        _ => default,
    }
}

fn parse_projection(args: &Value, key: &str) -> Option<Projection> {
    let nums = args.get(key).and_then(Value::numbers)?;
    (nums.len() == 6).then(|| Projection([nums[0], nums[1], nums[2], nums[3], nums[4], nums[5]]))
}

fn parse_point(args: &Value, key: &str) -> Option<[f64; 2]> {
    let nums = args.get(key).and_then(Value::numbers)?;
    (nums.len() == 2).then(|| [nums[0], nums[1]])
}

fn parse_rect(args: &Value, key: &str) -> Option<Rect> {
    let nums = args.get(key).and_then(Value::numbers)?;
    (nums.len() == 4).then(|| Rect {
        left: nums[0],
        top: nums[1],
        right: nums[2],
        bottom: nums[3],
    })
}

fn pack_handle(handle: &Handle, out: &mut Vec<f64>) {
    let kind_bit = u32::from(handle.kind == Kind::Segment);
    let action_bits = match handle.action {
        Action::Move => 0u32,
        Action::Pose => 1u32,
        Action::Select => 2u32,
    };
    let flags = kind_bit
        | (u32::from(handle.selected) << 1)
        | (u32::from(handle.joined) << 2)
        | (u32::from(handle.is_static) << 3)
        | (u32::from(handle.ik) << 4)
        | (u32::from(handle.connector) << 5)
        | (action_bits << 6);
    let rgb = ((handle.color[0] as u32) << 16) | ((handle.color[1] as u32) << 8) | (handle.color[2] as u32);
    out.extend_from_slice(&[
        handle.slot as f64,
        handle.uid as f64,
        handle.joint as f64,
        handle.id as f64,
        handle.point[0],
        handle.point[1],
        flags as f64,
        rgb as f64,
        handle.radius,
        handle.screen_radius,
    ]);
}

struct OwnedHandleOptions {
    selected_uid: Option<u32>,
    selected_uids: Option<HashSet<u32>>,
    selected_joint: i32,
    selected_handle_ids: Option<HashSet<u32>>,
    selected_branch: bool,
    builder: bool,
    hidden_uids: Option<HashSet<u32>>,
    locked_uids: Option<HashSet<u32>>,
    show_unselected: bool,
    show_static: bool,
    attaching: bool,
    allow_static_manipulation: bool,
    select_static: bool,
    join_target_uids: Option<HashSet<u32>>,
    spatial_mode: SpatialMode,
    show_detailed: bool,
    view_scale: f64,
    auto_size: bool,
    min_diameter: f64,
    max_diameter: f64,
}

impl OwnedHandleOptions {
    fn from_value(args: &Value) -> Self {
        let spatial_mode = match args.get("spatialMode").and_then(Value::as_str) {
            Some("rotate") => SpatialMode::Rotate,
            Some("figure") => SpatialMode::Figure,
            _ => SpatialMode::Pose,
        };
        Self {
            selected_uid: opt_u32(args, "selectedUid"),
            selected_uids: u32_set(args, "selectedUids"),
            selected_joint: opt_f64(args, "selectedJoint").map_or(-1, |v| v as i32),
            selected_handle_ids: u32_set(args, "selectedHandleIds"),
            selected_branch: flag(args, "selectedBranch", false),
            builder: flag(args, "builder", false),
            hidden_uids: u32_set(args, "hiddenUids"),
            locked_uids: u32_set(args, "lockedUids"),
            show_unselected: flag(args, "showUnselected", true),
            show_static: flag(args, "showStatic", false),
            attaching: flag(args, "attaching", false),
            allow_static_manipulation: flag(args, "allowStaticManipulation", false),
            select_static: flag(args, "selectStatic", false),
            join_target_uids: u32_set(args, "joinTargetUids"),
            spatial_mode,
            show_detailed: flag(args, "showDetailed", false),
            view_scale: opt_f64(args, "viewScale").unwrap_or(1.0),
            auto_size: flag(args, "autoSize", true),
            min_diameter: opt_f64(args, "minDiameter").unwrap_or(4.0),
            max_diameter: opt_f64(args, "maxDiameter").unwrap_or(10.0),
        }
    }

    fn as_options(&self) -> HandleOptions<'_> {
        HandleOptions {
            selected_uid: self.selected_uid,
            selected_uids: self.selected_uids.as_ref(),
            selected_joint: self.selected_joint,
            selected_handle_ids: self.selected_handle_ids.as_ref(),
            selected_branch: self.selected_branch,
            builder: self.builder,
            hidden_uids: self.hidden_uids.as_ref(),
            locked_uids: self.locked_uids.as_ref(),
            show_unselected: self.show_unselected,
            show_static: self.show_static,
            attaching: self.attaching,
            allow_static_manipulation: self.allow_static_manipulation,
            select_static: self.select_static,
            join_target_uids: self.join_target_uids.as_ref(),
            spatial_mode: self.spatial_mode,
            show_detailed: self.show_detailed,
            view_scale: self.view_scale,
            auto_size: self.auto_size,
            min_diameter: self.min_diameter,
            max_diameter: self.max_diameter,
        }
    }
}

impl Editor {
    /// Visible canvas handle descriptors packed as flat numbers (`[count, slot, uid, joint, id, x, y, flags, rgb, radius, screenRadius, ...]`).
    pub(crate) fn interface_handles_packet(&self, args: &Value) -> Result<Vec<f64>, EditError> {
        let motion = flag(args, "motion", false);
        let Some(shown) = self.shown_scene(motion, crate::shown::Flavor::Composed)? else {
            return Ok(Vec::new());
        };
        let owned = OwnedHandleOptions::from_value(args);
        let built = styk_eval::picking::handles(&shown.scene, &shown.frame, &owned.as_options())
            .map_err(|error| EditError::Invalid(format!("handle query failed: {error:?}")))?;
        let mut out = Vec::with_capacity(1 + built.handles.len() * 10);
        out.push(built.handles.len() as f64);
        for handle in &built.handles {
            pack_handle(handle, &mut out);
        }
        Ok(out)
    }

    /// Runs `styk_eval::picking::pick_handle` directly against the shown scene in Rust.
    /// Returns an empty packet on miss, or 11 words `[slot, uid, joint, id, x, y, flags, rgb, radius, screenRadius, distanceSquared]` on hit.
    pub(crate) fn interface_pick_handle(&self, args: &Value) -> Result<Vec<f64>, EditError> {
        let Some(point) = parse_point(args, "point") else {
            return Ok(Vec::new());
        };
        let motion = flag(args, "motion", false);
        let Some(shown) = self.shown_scene(motion, crate::shown::Flavor::Composed)? else {
            return Ok(Vec::new());
        };
        let owned = OwnedHandleOptions::from_value(args);
        let built = styk_eval::picking::handles(&shown.scene, &shown.frame, &owned.as_options())
            .map_err(|error| EditError::Invalid(format!("handle pick failed: {error:?}")))?;
        let pick_options = PickOptions {
            nearest: flag(args, "nearest", false),
            preferred_uid: opt_u32(args, "preferredUid"),
            min_radius: opt_f64(args, "minRadius").unwrap_or(0.0),
            radius: opt_f64(args, "radius"),
            projection: parse_projection(args, "projection"),
        };
        let Some(hit) = styk_eval::picking::pick_handle(&built.handles, point, &pick_options) else {
            return Ok(Vec::new());
        };
        let mut out = Vec::with_capacity(11);
        pack_handle(&built.handles[hit.handle], &mut out);
        out.push(hit.distance_squared);
        Ok(out)
    }

    /// Runs `styk_eval::picking::pick_segment` directly against the shown scene's `raw_segments` in Rust,
    /// avoiding JS `EngineGroup` segment materialization on dense scenes.
    ///
    /// When `candidates` (`[handleIndex, slot, uid, joint, id, ...]`) is supplied by JS (from already-cached
    /// handle descriptors), those exact poseable handles are tested in reverse order; otherwise Rust builds
    /// the handle list from the handle options in `args`.
    /// Returns empty on miss, or `[handleIndex, slot, uid, joint, id, distanceSquared]`.
    pub(crate) fn interface_pick_segment(&self, args: &Value) -> Result<Vec<f64>, EditError> {
        let Some(point) = parse_point(args, "point") else {
            return Ok(Vec::new());
        };
        let motion = flag(args, "motion", false);
        let Some(shown) = self.shown_scene(motion, crate::shown::Flavor::Composed)? else {
            return Ok(Vec::new());
        };
        let pick_options = SegmentPickOptions {
            uid: opt_u32(args, "uid"),
            scale: opt_f64(args, "scale").unwrap_or(1.0),
            padding: opt_f64(args, "padding").unwrap_or(8.0),
        };
        if let Some(flat) = args.get("candidates").and_then(Value::numbers) {
            let mut handles = Vec::with_capacity(flat.len() / 5);
            let mut indices = Vec::with_capacity(flat.len() / 5);
            for chunk in flat.chunks_exact(5) {
                indices.push(chunk[0]);
                handles.push(Handle {
                    slot: chunk[1] as u32,
                    uid: chunk[2] as u32,
                    joint: chunk[3] as i32,
                    id: chunk[4] as u32,
                    kind: Kind::Segment,
                    point: [0.0, 0.0],
                    selected: false,
                    joined: false,
                    is_static: false,
                    ik: false,
                    connector: false,
                    action: Action::Pose,
                    color: [0, 0, 0],
                    radius: 0.0,
                    screen_radius: 0.0,
                });
            }
            let Some(hit) = styk_eval::picking::pick_segment(&shown.scene, &shown.frame, &handles, point, &pick_options)
                .map_err(|error| EditError::Invalid(format!("segment pick failed: {error:?}")))?
            else {
                return Ok(Vec::new());
            };
            let h = handles[hit.handle];
            return Ok(vec![
                indices[hit.handle],
                h.slot as f64,
                h.uid as f64,
                h.joint as f64,
                h.id as f64,
                hit.distance_squared,
            ]);
        }
        let owned = OwnedHandleOptions::from_value(args);
        let built = styk_eval::picking::handles(&shown.scene, &shown.frame, &owned.as_options())
            .map_err(|error| EditError::Invalid(format!("segment pick handles failed: {error:?}")))?;
        let Some(hit) = styk_eval::picking::pick_segment(&shown.scene, &shown.frame, &built.handles, point, &pick_options)
            .map_err(|error| EditError::Invalid(format!("segment pick failed: {error:?}")))?
        else {
            return Ok(Vec::new());
        };
        let h = built.handles[hit.handle];
        Ok(vec![
            hit.handle as f64,
            h.slot as f64,
            h.uid as f64,
            h.joint as f64,
            h.id as f64,
            hit.distance_squared,
        ])
    }

    /// Marquee selection over the shown scene in Rust (`styk_eval::picking::origin_intersects_marquee` /
    /// `bounds_intersects_marquee`), returning matching figure UIDs as a flat `Vec<f64>`.
    pub(crate) fn interface_pick_marquee(&self, args: &Value) -> Result<Vec<f64>, EditError> {
        let Some(rect) = parse_rect(args, "rect") else {
            return Ok(Vec::new());
        };
        let projection = parse_projection(args, "projection").unwrap_or(Projection::IDENTITY);
        let origins_mode = args.get("mode").and_then(Value::as_str) == Some("origins");
        let motion = flag(args, "motion", false);
        let Some(shown) = self.shown_scene(motion, crate::shown::Flavor::Composed)? else {
            return Ok(Vec::new());
        };
        let hidden = u32_set(args, "hiddenUids");
        let locked = u32_set(args, "lockedUids");
        let count = shown.frame.objects.len();
        let candidate_slots: Vec<usize> = (0..count)
            .filter(|&slot| {
                if !shown.scene.objects.get(slot).is_some_and(|g| g.resolved) {
                    return false;
                }
                let uid = shown.frame.objects[slot].uid;
                !hidden.as_ref().is_some_and(|s| s.contains(&uid))
                    && !locked.as_ref().is_some_and(|s| s.contains(&uid))
            })
            .collect();
        if candidate_slots.is_empty() {
            return Ok(Vec::new());
        }
        let mut matched = Vec::new();
        if origins_mode {
            for &slot in &candidate_slots {
                if styk_eval::picking::origin_intersects_marquee(&shown.scene, &shown.frame, slot, rect, projection)
                    .unwrap_or(false)
                {
                    matched.push(shown.frame.objects[slot].uid as f64);
                }
            }
        } else {
            let owned_bounds;
            let bounds: &[Option<[f64; 4]>] = if let Some(cached) = shown.bounds_cache.get() {
                cached
            } else {
                owned_bounds = styk_eval::drawlist::app_bounds_of(&shown.scene, shown.prepared.doc.as_ref(), &candidate_slots);
                &owned_bounds
            };
            for &slot in &candidate_slots {
                let box_rect = bounds.get(slot).copied().flatten().map(|[l, t, r, b]| Rect {
                    left: l,
                    top: t,
                    right: r,
                    bottom: b,
                });
                if styk_eval::picking::bounds_intersects_marquee(&shown.scene, &shown.frame, slot, box_rect, rect, projection)
                    .unwrap_or(false)
                {
                    matched.push(shown.frame.objects[slot].uid as f64);
                }
            }
        }
        Ok(matched)
    }
}

#[cfg(test)]
mod tests {
    use crate::session::Session;

    #[test]
    fn session_picking_queries_match_direct_eval_picking() {
        let doc = std::fs::read_to_string(
            std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../styk-eval/tests/fixtures/channels/channels-pose.sheet.json"),
        )
        .unwrap();
        let value = styk_doc::json::parse(doc.as_bytes()).unwrap();
        let mut session = Session::start(value, "{}").unwrap();
        let view = r#"{"tick":11,"frameIndex":0}"#;

        // 1. Compact handles packet returns all visible handles.
        let packet = session.query_packet("handlesPacket", r#"{"showUnselected":true,"viewScale":1}"#, view).unwrap();
        let count = packet[0] as usize;
        assert!(count > 4, "expected handles across all figures, got {count}");
        assert_eq!(packet.len(), 1 + count * 10);

        // 2. Pick the first handle's exact point -> hits a handle at distance 0.
        let hx = packet[1 + 4];
        let hy = packet[1 + 5];
        let hit = session
            .query_packet(
                "pickHandle",
                &format!(r#"{{"point":[{hx},{hy}],"nearest":true,"minRadius":8,"showUnselected":true,"viewScale":1}}"#),
                view,
            )
            .unwrap();
        assert_eq!(hit.len(), 11);
        assert!(hit[10] < 1e-9, "exact hit should have ~0 distance squared");

        // 3. Segment-body pick at midpoint of a poseable segment using compact candidate tuples.
        let mut seg_hit = Vec::new();
        for i in 0..count {
            let base = 1 + i * 10;
            let joint = packet[base + 2] as i32;
            let flags = packet[base + 6] as u32;
            let action = (flags >> 6) & 3;
            if joint >= 0 && action == 1 {
                let px = packet[base + 4];
                let py = packet[base + 5];
                let slot = packet[base];
                let uid = packet[base + 1];
                let id = packet[base + 3];
                seg_hit = session
                    .query_packet(
                        "pickSegment",
                        &format!(
                            r#"{{"point":[{px},{py}],"scale":1,"padding":8,"candidates":[{i},{slot},{uid},{joint},{id}]}}"#
                        ),
                        view,
                    )
                    .unwrap();
                if !seg_hit.is_empty() {
                    assert_eq!(seg_hit[0], i as f64);
                    assert_eq!(seg_hit[2], uid);
                    break;
                }
            }
        }
        assert!(!seg_hit.is_empty(), "expected at least one poseable line segment to pick");

        // 4. Marquee selection over a huge rectangle matches all figures (both origins and bounds modes).
        let origins = session
            .query_packet(
                "pickMarquee",
                r#"{"mode":"origins","rect":[-10000,-10000,10000,10000],"projection":[1,0,0,1,0,0]}"#,
                view,
            )
            .unwrap();
        let bounds = session
            .query_packet(
                "pickMarquee",
                r#"{"mode":"bounds","rect":[-10000,-10000,10000,10000],"projection":[1,0,0,1,0,0]}"#,
                view,
            )
            .unwrap();
        assert_eq!(origins.len(), 4);
        assert_eq!(bounds.len(), 4);

        // Hidden figures are excluded by marquee selection.
        let hidden = session
            .query_packet(
                "pickMarquee",
                r#"{"mode":"origins","rect":[-10000,-10000,10000,10000],"projection":[1,0,0,1,0,0],"hiddenUids":[1,2]}"#,
                view,
            )
            .unwrap();
        assert_eq!(hidden.len(), 2);
    }
}
