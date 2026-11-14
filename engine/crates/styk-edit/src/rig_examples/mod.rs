//! The rig examples: sixteen small editable figures of the gallery (Build ▸ Examples) and six constraint rigs the
//! regression suite and the benchmarks open, each as a whole one-figure document.
//!
//! Every example is made of ordinary segments, fills and rig constraints; nothing in the evaluator knows them. The
//! documents are the ones the JavaScript builders of `src/rig-examples.mjs` and its companions made, byte for byte (the
//! fixtures under `tests/fixtures/rig-examples/` were recorded from them once): keys come out in the order those
//! builders wrote them, and every number is computed in the order they computed it, with V8's `Math` (styk-math).

use styk_doc::Value;

mod connectors;
mod constraints;
mod kit;
mod mechanisms;
mod solids;

use kit::{n, nums, obj, s, Kit, Seg};

/// One example of the gallery, as its list shows it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Example {
    /// The id that names it to [`document`] (`"counter-rotating-gears"`).
    pub id: &'static str,
    /// Its English name; the interface shows its translation.
    pub name: &'static str,
    /// What to try with it, in English; the solids have none.
    pub description: Option<&'static str>,
    /// The 1-based position, in the figure's segment list, of the control a person is meant to try first.
    pub control: u32,
}

/// What a builder returns: the figure under construction, and what the document records of its 3D projection and its
/// sliding controls.
struct Built {
    kit: Kit,
    projection: Option<Value>,
    sliders: Option<Vec<f64>>,
}

enum Builder {
    /// Built with the construction kit: its own colours and fills.
    Kit(fn() -> Built),
    /// Listed outright and coloured from the palette.
    Listed(fn() -> Vec<Seg>),
}

const fn example(
    id: &'static str,
    name: &'static str,
    description: Option<&'static str>,
    control: u32,
) -> Example {
    Example {
        id,
        name,
        description,
        control,
    }
}

/// The gallery, in its order (mechanisms, solids, connector constructions), with each builder.
const GALLERY: [(Example, Builder); 16] = [
    (example("counter-rotating-gears", "Counter-rotating gears", Some("Turn Drive. The orange wheel counter-rotates through a -1 parent angle lock; the blue and orange pins make the relationship visible."), 4), Builder::Kit(mechanisms::counter_rotating_gears)),
    (example("folding-fan", "Folding fan", Some("Open the fan with one control. Nine ribs use fractional parent rotation multipliers; the filled leaves remain connected between them."), 2), Builder::Kit(mechanisms::folding_fan)),
    (example("accordion-screen-3d", "Accordion screen", Some("Fold four connected panels. Alternating angle locks turn adjacent panels in opposite directions; Smart Stretch projects depth while the vertical rails stay rigid."), 3), Builder::Kit(mechanisms::accordion_screen)),
    (example("expanding-crate-3d", "Expanding crate", Some("Expand the width. Signed stretch retracts the depth in the opposite direction, with an impulse reset along each receding edge. Corner hardware remains rigid."), 2), Builder::Kit(mechanisms::expanding_crate)),
    (example("perspective-conveyor-3d", "Perspective conveyor", Some("Move Travel to send the orange frame toward the vanishing point. Its connector slide drives negative stretch; per-corner impulse resets shrink both dimensions."), 3), Builder::Kit(mechanisms::perspective_conveyor)),
    (example("solid-box-3d", "Box", None, 1), Builder::Kit(solids::box_solid)),
    (example("solid-cylinder-3d", "Cylinder", None, 1), Builder::Kit(solids::cylinder)),
    (example("solid-wedge-3d", "Wedge", None, 1), Builder::Kit(solids::wedge)),
    (example("solid-pyramid-3d", "Pyramid", None, 1), Builder::Kit(solids::pyramid)),
    (example("solid-gem-3d", "Gem", None, 1), Builder::Kit(solids::gem)),
    (example("glass-cube-3d", "Glass cube", Some("Drag Turn to rotate the cube in depth. Ctrl-drag Depth to change the viewing angle. The orange bead slides along a diagonal between moving corners."), 1), Builder::Kit(connectors::glass_cube)),
    (example("wire-globe-3d", "Meridian globe", Some("Turn a connected globe with latitude rings, meridians and a highlighted equator. Ctrl-drag Depth to flatten or deepen the projection."), 1), Builder::Kit(connectors::wire_globe)),
    (example("double-helix-3d", "Double helix", Some("Rotate a DNA-style double helix. Each rung stays connected to both twisting strands; the purple midpoint marker can travel across its rung."), 1), Builder::Kit(connectors::double_helix)),
    (example("perspective-tunnel-3d", "Perspective tunnel", Some("Move the vanishing-point control to reshape a corridor. Its five cross-sections attach to sliding connector joints. Slide a section to change the depth spacing."), 1), Builder::Kit(connectors::perspective_tunnel)),
    (example("orbital-gyroscope-3d", "Orbital gyroscope", Some("Three independent connector hoops orbit one center. Drag each Turn control; Ctrl-drag its Depth control to tilt the ring. The highlighted spokes make each rotation visible."), 1), Builder::Kit(connectors::orbital_gyroscope)),
    (example("turbine-3d", "Turbine assembly", Some("Rotate eight connected blades inside a fixed cylindrical housing. Ctrl-drag Depth to change the projection. All blade faces and housing struts remain editable."), 1), Builder::Kit(connectors::turbine)),
];

/// The constraint rigs, which [`document`] builds but the gallery does not list.
const TEST_RIGS: [(Example, Builder); 6] = [
    (example("sliding-carriage", "Sliding carriage", Some("Slide the connector joint to move the carriage along its rail. The carriage remains rigid."), 3), Builder::Listed(constraints::sliding_carriage)),
    (example("articulated-piston", "Articulated piston", Some("Rotate the crank. The piston spans two independent anchors and its sleeve follows the middle joint."), 2), Builder::Listed(constraints::articulated_piston)),
    (example("telescoping-panels", "Telescoping panels", Some("Stretch the extension control. Panel spacing changes while each panel keeps its width."), 1), Builder::Listed(constraints::telescoping_panels)),
    (example("flexing-muscle", "Flexing muscle", Some("Bend the forearm. The span across the arm controls a muscle that thickens as it shortens."), 2), Builder::Listed(constraints::flexing_muscle)),
    (example("stretchy-mouth", "Stretchy mouth", Some("Stretch the mouth-width control. Lip details follow the span; teeth retain their size."), 2), Builder::Listed(constraints::stretchy_mouth)),
    (example("nested-curve-controls", "Nested curve controls", Some("Slide either construction connector. Their middle joints anchor a third connector and its attached marker."), 4), Builder::Listed(constraints::nested_curve_controls)),
];

/// The colours of listed segments, by position: `palette[i % 4]`.
const PALETTE: [[f64; 3]; 4] = [
    [13.0, 153.0, 255.0],
    [81.0, 111.0, 135.0],
    [118.0, 172.0, 208.0],
    [232.0, 154.0, 56.0],
];

/// The sixteen examples of the gallery, in the order it lists them.
pub fn gallery() -> impl ExactSizeIterator<Item = Example> {
    GALLERY.iter().map(|(example, _)| *example)
}

/// The document of the example `id`, or `None` when no example has that id.
///
/// `id` is one of [`gallery`]'s ids or a constraint rig's (`sliding-carriage`, `articulated-piston`,
/// `telescoping-panels`, `flexing-muscle`, `stretchy-mouth`, `nested-curve-controls`). The document is a whole native
/// project (format 5, 640 × 460 at 24 frames per second) with one figure type (id 1, named after the example) and one
/// keyframe holding one instance of it (unique id 1) at (320, 230) in its rest pose. The figure's
/// `_styk.rigExample` records the example's id, description, first control and, for some, its 3D projection and sliding
/// controls. Each call builds a new document; nothing is shared between calls.
pub fn document(id: &str) -> Option<Value> {
    let (example, builder) = GALLERY
        .iter()
        .chain(TEST_RIGS.iter())
        .find(|(example, _)| example.id == id)?;
    let (segments, polyfills, projection, sliders) = match builder {
        Builder::Kit(build) => {
            let built = build();
            (
                built.kit.segments,
                built.kit.polyfills,
                built.projection,
                built.sliders,
            )
        }
        Builder::Listed(list) => {
            let mut segments = list();
            for (i, segment) in segments.iter_mut().enumerate() {
                segment.color = PALETTE[i % PALETTE.len()];
            }
            (segments, Vec::new(), None, None)
        }
    };
    let mut rig_example = vec![("id", s(example.id))];
    if let Some(description) = example.description {
        rig_example.push(("description", s(description)));
    }
    rig_example.push(("control", n(example.control as f64)));
    if let Some(projection) = projection {
        rig_example.push(("projection", projection));
    }
    if let Some(sliders) = sliders {
        rig_example.push(("sliders", nums(&sliders)));
    }
    let angles: Vec<f64> = segments.iter().map(|segment| segment.angle).collect();
    let figure = obj(&[
        ("figure_type_id", n(1.0)),
        ("name", s(example.name)),
        (
            "segments",
            Value::array(segments.iter().map(Seg::value).collect()),
        ),
        ("segment_count", n(segments.len() as f64)),
        ("polyfills", Value::array(polyfills)),
        ("image_assets", Value::array(Vec::new())),
        ("text_assets", Value::array(Vec::new())),
        (
            "_styk",
            obj(&[
                ("colorMode", s("segments")),
                ("rigExample", obj(&rig_example)),
            ]),
        ),
    ]);
    let object = obj(&[
        ("object_slot", n(0.0)),
        ("unique_id", n(1.0)),
        ("figure_type_id", n(1.0)),
        ("root_x", n(320.0)),
        ("root_y", n(230.0)),
        ("scale", n(1.0)),
        ("color_override_raw", n(0.0)),
        ("field28", n(0.0)),
        ("angles", nums(&angles)),
        ("len_flag", n(0.0)),
        ("lengths", Value::array(Vec::new())),
        ("bend_flag", n(0.0)),
        ("bends", Value::array(Vec::new())),
        ("join", Value::Null),
    ]);
    let camera = obj(&[
        ("is_default", Value::Bool(true)),
        ("x", n(0.0)),
        ("y", n(0.0)),
        ("scale", n(1.0)),
        ("angle_rad", n(0.0)),
    ]);
    let frame = obj(&[
        ("duration_raw", n(1.0)),
        ("background_id", n(0.0)),
        ("background_id_b", n(0.0)),
        ("background_mix", n(0.0)),
        ("camera", camera),
        ("objects", Value::array(vec![object])),
        ("object_draw_order", nums(&[0.0])),
        ("object_draw_order_unique_ids", nums(&[1.0])),
    ]);
    Some(obj(&[
        ("version", n(5.0)),
        ("canvas_width", n(640.0)),
        ("canvas_height", n(460.0)),
        ("fps", n(24.0)),
        ("auto_easing", Value::Bool(false)),
        ("auto_easing_disabled_raw", n(1.0)),
        ("figure_types", Value::array(vec![figure])),
        ("backgrounds", Value::array(Vec::new())),
        ("keyframes", Value::array(vec![frame])),
        (
            "_styk",
            obj(&[
                ("format", s("StykAnimate")),
                ("format_version", n(1.0)),
                ("name", s(example.name)),
            ]),
        ),
    ]))
}

/// [`document`] as JSON text, written as `JSON.stringify` writes it.
pub fn document_json(id: &str) -> Option<String> {
    document(id).map(|document| styk_doc::json::to_string(&document))
}
