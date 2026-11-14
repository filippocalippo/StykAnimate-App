# Engine: box figures

A box figure is a character whose parts are boxes with pictures on their faces, drawn flat in one of a fixed number of
turned views ([BLOCKS.md](../BLOCKS.md) is the contract of the whole feature). This page is the engine's side: the
exact meaning of what a document stores, the typed views `styk_eval::boxes` reads it into, what is refused and the
limits. Built so far: reading, validating and keeping the records (this page). Not built yet: everything a box
figure does on the stage ([below](#not-built-yet)).

## Contract

- **A box figure is a figure.** Its parts are its segments: the figure carries `_styk.box`, each part's segment
  `_stykBox`, each pose `_stykBox`. A segment of a part with cubes stays an image segment naming the figure's
  texture, so a build that does not know boxes opens, saves and draws the document (as one picture per part).
- **Typed views** (`styk_eval::boxes`): `Figure::box_figure` ([`BoxFigure`](#the-figure)), `Segment::box_part`
  ([`Part`](#a-part)), `Object::box_pose` ([`Pose`](#a-pose)). A figure that is not a box figure has none of them.
- **Reading mends nothing.** A box record that does not make sense ([below](#what-is-left-out)) is left out of the
  typed views with the reason in `Document::notes`, as an invalid 3D mesh is: a figure's boxes go as a whole (the
  figure is drawn from its segments alone, no part keeps a box) and a pose loses only its box pose. Nothing panics on
  any value (`styk-edit/tests/load_robust.rs`).
- **A box record never stops a document from opening.** The editor's load (`styk_edit::load`) checks nothing of
  them and changes nothing: a box figure of a later version, or one a damaged file holds, opens, is noted, and keeps
  its records for a build that can read them.
- **What is not read is kept.** The store keeps every field of every record (`source`, a field a later version
  adds), and a save writes a box figure back byte for byte (`styk-engine/tests/save.rs`).
- **A pose's box is held between keys.** Facing, turns, tilts and the step count never interpolate: the typed tween
  and the record tween keep the earlier key's `_stykBox` until the next key (`styk-eval/tests/boxes.rs`). A swing is
  the segment's ordinary angle and tweens as any other.
- **Read once.** A part is read once per `_stykBox` record: the loader keeps it by the record's address (released
  with the record, `Loader::release_unused`), so a figure redefined around unchanged parts (renamed, given another
  picture) reads none of them again. The figure's own view is kept with the figure record, as every figure's is. A
  pose being dragged keeps the box pose of an unchanged `_stykBox` record (`Loader::edit_frame_reusing_ik`); a pose
  with `_stykBox` is rich data, so the field-level shortcut that reuses a pose whose angles alone changed does not
  apply to it (`load.rs`, `object_reusing_ik`).

## The stored form

**Space.** Texels of the texture, right-handed: +Y up, +Z the character's front, +X the character's left (its right
arm is at negative X). The feet stand on Y = 0, the figure is centred on X = 0 and Z = 0. Every coordinate and size
is within ±100,000 texels and finite; angles are finite degrees.

**The figure**, `_styk.box = {version, unit, steps, texture: {w, h}, source?}`:

| Field | Meaning |
| --- | --- |
| `version` | 1. Another version is left out ("a box figure of version 2"). |
| `unit` | Scene units per texel, above 0. |
| `steps` | 8 or 16: the views a full turn has, the default of the figure's poses. |
| `texture` | Width and height of the texture in texels, whole numbers from 1 to 1,024. `uv` is measured in them; the picture itself may be finer (a multiple). |
| `source` | Where the pictures came from (Game art in [BLOCKS.md](../BLOCKS.md)); not read by the engine. |

**A part**, a segment's `_stykBox = {pivot, end, rest?, node?, cubes}`:

| Field | Meaning |
| --- | --- |
| `pivot` | `[x, y, z]`: where the part turns, tilts and swings, and hangs from its parent. |
| `end` | `[x, y, z]`: the far end of its bone, where its handle is (the hand of an arm, the top of a head). |
| `rest` | `[rx, ry, rz]` degrees, absent 0: the part's orientation before any pose, about its pivot, the matrix `Rz(rz) · Ry(ry) · Rx(rx)` (X applied first), each positive angle counter-clockwise seen from the positive end of its axis. |
| `node` | `true`: a place to join to (a hand). It has no cubes and its end is its pivot. |
| `cubes` | The boxes, absent or empty for none. |

The part's parent is its segment's parent; a part whose segment hangs from a segment without a box hangs from the
closest part above it, or from the figure's root.

**A cube**, `{origin, size, uv, mirror?, rotation?, pivot?, layer?}`:

| Field | Meaning |
| --- | --- |
| `origin` | The minimum corner. |
| `size` | `[w, h, d]` along X, Y and Z, not negative, not necessarily whole. |
| `uv` | `[u, v]`, the box layout; or a picture per face (below). |
| `mirror` | `true` swaps the right and left pictures of a box layout and flips every picture left to right. |
| `rotation` | `[rx, ry, rz]` degrees about `pivot` (absent: the cube's centre), meaning as `rest`, applied before the part's orientation. |
| `layer` | 1: a skin's second layer (a hat over a head), drawn over the closest cube of layer 0 before it in the part, at that cube's place and size, face for face, only where its picture has ink. A reader of game art turns a slightly inflated overlay into this; any other inflation is applied to `origin` and `size` by the reader, so the stored form has no inflate. |

Faces are named from the character: `front` (+Z), `back` (−Z), `right` (−X), `left` (+X), `top` (+Y), `bottom` (−Y).
The **box layout** at `[u, v]`, with `W = floor(w)`, `H = floor(h)`, `D = floor(d)`:

| Face | Picture `(u, v, width, height)` |
| --- | --- |
| top | `(u+D, v, W, D)` |
| bottom | `(u+D+W, v, W, D)` |
| right | `(u, v+D, D, H)` |
| front | `(u+D, v+D, W, H)` |
| left | `(u+D+W, v+D, D, H)` |
| back | `(u+2D+W, v+D, W, H)` |

**A picture per face** is an object with any of the six face names, each `{"uv": [u, v], "size": [w, h]}`: the
picture's corner `(u, v)` and its extent from there, a negative size flipping it. A face that is absent is not drawn;
another name is not a face and is kept unread.

How a picture lies on its face: seen from outside, the strip right, front, left, back reads left to right going around
the character, each picture upright; the top's lower edge meets the front's upper edge; the bottom reads left to right
as the top does, with its lower edge at the front too (so seen from below it is mirrored: the game's own layout).
`Face::corners` says it exactly.

**A pose**, the object's `_stykBox = {facing?, steps?, parts?: {"<segment id>": {turn?, tilt?}}}`, angles in degrees,
an absent value 0:

| Field | Meaning |
| --- | --- |
| `facing` | The whole figure's turn about the upright axis: at 0 the front faces the viewer; positive turns the front toward the viewer's right, so at 90 the character is seen from its right side. |
| `steps` | 8 or 16, in place of the figure's. |
| `parts` | By segment id (a whole number from 1 to 65,535 written plainly), in ascending order: `turn` adds to the turn of everything above the part; `tilt` is the part's own, positive raising its front. |

Values are stored as given and rounded to a view when evaluated (`boxes::step_index`: the nearest step, a half away
from zero, wrapped into `0..steps`), so changing the step count never invalidates a key. A box pose on a figure that
is not a box figure is kept and not used.

**The box model** is the JSON a reader of game art hands to the engine when a character is made: the stored form of
the parts before they are segments.

```json
{ "version": 1, "name": "Zombie", "texture": {"w": 64, "h": 64}, "steps": 8,
  "parts": [ { "id": "body", "name": "Body", "parent": null,
               "pivot": [0, 12, 0], "end": [0, 24, 0], "rest": [0, 0, 0],
               "cubes": [ { "origin": [-4, 12, -2], "size": [8, 12, 4], "uv": [16, 16] } ] },
             { "id": "rightHand", "name": "Right hand", "parent": "rightArm", "node": true,
               "pivot": [-6, 12, 0], "end": [-6, 12, 0], "cubes": [] } ] }
```

`id` is unique and not empty; `name` is shown (absent: the id); `parent` names a part before it, or is `null` (or
absent) for one that hangs from the root, so parts come parent before child and cannot form a ring. Everything else a
part holds is exactly what its segment stores in `_stykBox`. `boxes::parse_model` reads it into `Model` (the parts as
`Part`s, the same type a figure's segments hold) or refuses it with the reason; the command that builds a figure from
one is not written yet.

## Typed views

### The figure

`BoxFigure` (`Figure::box_figure`): `version`, `unit`, `steps`, `texture`, and what the parts need worked out once:

- `order`: the segments that are parts, every parent before its children (the figure's plan is breadth first from
  the root, so its order, filtered, is that order);
- `parent`: for each part in `order`, the position of its parent part in `order`, or `u32::MAX` at the root;
- `cube_start`: where each part's cubes start in the ink list, one more entry than parts;
- `asset`: the image asset (`Segment::asset`) every part with cubes draws, the figure's texture;
- the **ink** of every face, once known ([below](#ink)).

### A part

`Part` (`Segment::box_part`): `pivot`, `end`, `rest`, `node`, `cubes`, and `rest_matrix`, the rest orientation as
a rotation matrix (rows), from `styk-math`'s sine and cosine so that every platform has the same bits.

`Cube`: the stored fields (`origin`, `size`, `uv` as stored, `mirror`, `rotation`, `pivot` resolved to the centre
when absent, `layer`) and, worked out once:

- `faces`: each face's picture as `FaceRect {u, v, w, h}` by `Face` (front, back, right, left, top, bottom), mirror
  applied: the texel corner `(u, v)` lands on the face's upper-left corner and the picture extends `w` across and
  `h` down from there (negative flips). `None` for a face that is absent or covers no texel;
- `under`: for a cube of layer 1, the cube it lies on;
- `corners`: the eight corners where the cube is drawn, its own rotation applied (a cube of layer 1 has the corners
  of the cube under it). Corner `i` is at the largest X when `i & 1` is set, the largest Y when `i & 2` is, the
  largest Z when `i & 4` is. `Face::corners()` (`FACE_CORNERS`) names the corners a face's picture goes on: upper-left,
  upper-right, lower-right, lower-left.

### A pose

`Pose` (`Object::box_pose`): `facing`, `steps` (`None`: the figure's; `Pose::steps_in`), `parts` (a `BTreeMap` by
segment id of `PartPose {turn, tilt}`; `Pose::part` answers zero for a part it does not name).

### Ink

Which faces have any ink needs the decoded texture, which the loader never holds (pictures are decoded on the
workers). `BoxFigure::resolve_ink(segments, size, alpha)` is the hook a decode calls with the picture's size and a
pixel's alpha: a face has ink when a pixel whose centre lies in its picture is not transparent (a picture finer than
the texture is scaled). It is worked out once per definition and shared by every view of it (a style overlay
included); `BoxFigure::ink()` answers it after, `Ink::faces(figure, position, cube)` one cube's mask of `Face::bit`s.
Until a decode has called it, every face counts as inked: a face without ink draws nothing either way, so ink only
saves records. Nothing calls the hook yet: the package that draws box figures places it where the texture is decoded.

## What is left out

A figure's boxes are left out, and noted as `figure <id>: its boxes are left out: <reason>`, when:

- `_styk.box` is not a record, is of another version, or its `unit`, `steps` or `texture` are not as above;
- a segment has `_stykBox` and the figure has no `_styk.box`, or a `_stykBox` is not a record;
- a part's `pivot`, `end`, `rest` or a cube's `origin`, `size`, `rotation`, `pivot` or `uv` are not finite numbers in
  range, a size is negative, `mirror` or `node` is not true or false, `layer` is not 0 or 1, or `uv` is neither form;
- a node has cubes or an end apart from its pivot; a cube of layer 1 has no cube of layer 0 before it;
- a picture of a face that covers texels lies outside the texture;
- a part's segment hangs from a segment that is not there, or from a ring of segments;
- a part with cubes is not an image segment, or names another picture than the other parts;
- the figure has no part, or more parts or cubes than the limits.

A pose's box is left out, noted as `object <uid>: its box pose is left out: <reason>`, when it is not a record, its
`facing`, a `turn` or a `tilt` is not a finite number, `steps` is not 8 or 16, `parts` is not a record, an entry is not
a record, a key is not a segment id written plainly, or it names more parts than the limit. `null` is no box pose and
nothing to note.

## Limits

Stated in `styk_eval::boxes`:

| Limit | Value |
| --- | --- |
| Parts of a figure or a model (`MAX_PARTS`), and entries of a pose | 256 |
| Cubes of one part (`MAX_CUBES_PER_PART`) | 64 |
| Cubes of a figure (`MAX_CUBES`) | 1,024 |
| Texture side in texels (`MAX_TEXTURE`) | 1,024 |
| Distance of a coordinate or size from 0 (`MAX_COORDINATE`) | 100,000 texels |

The game's own shapes stay well inside them: the largest has 39 bones, a bone at most 7 cubes, a geometry at most 39
cubes, and the largest texture is 256 texels a side.

## Not built yet

Evaluation and drawing build on these types: a part's orientation from its rest, tilt, turn and swing, where it starts
under its parent, the joint at its end, faces pointing away left out, the depth order of parts, and the face records
(`F_FACE`, [rendering.md](rendering.md)); the commands that set facing, turns, tilts and steps and build a figure from a
box model; joins to a node; the Pivot export's refusal; the interface. Until then a box figure is drawn as its image
segments.

## Testing

`cargo test -p styk-eval --test suite -- boxes::` (`tests/boxes.rs`, its document made by the test in
`tests/support/boxes.rs`: nothing of any game); `cargo test -p styk-edit --test suite -- load:: load_robust::` (a box
figure opens as stored; damaged copies are refused or noted, never a panic); `cargo test -p styk-engine --test save --
box` (saved twice, the same bytes).
