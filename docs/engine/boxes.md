# Engine: box figures

A box figure is a character whose parts are boxes with pictures on their faces, drawn flat in one of a fixed number of
turned views ([BLOCKS.md](../BLOCKS.md) is the contract of the whole feature). This page is the engine's side: the
exact meaning of what a document stores, the typed views `styk_eval::boxes` reads it into, what is refused and the
limits, how a pose of one is evaluated and drawn, how figures joined to one are placed and ordered, items, and the
commands that make and change one. Built: reading, validating and keeping the records, evaluation, drawing, joins,
items as box models, [inverse kinematics](#inverse-kinematics) on its parts, what the interface reads of it, a tool that draws a model at every view, the [commands](#commands),
the Pivot export's refusal, and the interface ([BLOCKS.md](../BLOCKS.md#box-figures)).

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
- **A pose's box is held between keys, its roll and its parts' offsets tweened.** Facing, turns, tilts and the step count never
  interpolate: the typed tween and the record tween keep the earlier key's `_stykBox` until the next key
  (`styk-eval/tests/boxes.rs`), with its roll tweened as an angle is and each part's offset as a position is
  ([Between keys](#evaluation)). A swing is the segment's ordinary angle and tweens as any other.
- **Read once.** A part is read once per `_stykBox` record: the loader keeps it by the record's address (released
  with the record, `Loader::release_unused`), so a figure redefined around unchanged parts (renamed, given another
  picture) reads none of them again. The figure's own view is kept with the figure record, as every figure's is. A
  pose being dragged keeps the box pose of an unchanged `_stykBox` record (`Loader::edit_frame_reusing_ik`); a pose
  with `_stykBox` is rich data, so the field-level shortcut that reuses a pose whose angles alone changed does not
  apply to it (`load.rs`, `object_reusing_ik`).

## The stored form

**Space.** Texels of the texture, right-handed: +Y up, +Z the character's front, +X the character's left (its right
arm is at negative X). The origin is the figure's centre of weight, where it is held, moved, rolled, scaled and turned about,
and where its trunk turns: the hips of an upright character, the middle of the body of a long animal (a game-art reader puts it
there, [BLOCKS.md](../BLOCKS.md), "A model made for posing"); the figure is centred on X = 0. The engine reads any origin the
same way. Every coordinate and size is within ±100,000 texels and finite; angles are finite degrees.

**The figure**, `_styk.box = {version, unit, steps, texture: {w, h}, inherit?, item?, source?}`:

| Field | Meaning |
| --- | --- |
| `version` | 1. Another version is left out ("a box figure of version 2"). |
| `unit` | Scene units per texel, above 0. |
| `steps` | 8 or 16: the views a full turn has, the default of the figure's poses. |
| `texture` | Width and height of the texture in texels, whole numbers from 1 to 1,024. `uv` is measured in them; the picture itself may be finer (a multiple). |
| `inherit` | `true`: joined to a part of a box figure, the figure takes that part's orientation before its own facing ([Joins](#joins)); an item's does. Absent false; anything but true or false leaves the boxes out. |
| `item` | `true` marks an item (the figure list and the library tell items apart by it); not read by the engine. |
| `source` | Where the pictures came from (Game art in [BLOCKS.md](../BLOCKS.md)); not read by the engine. |

**A part**, a segment's `_stykBox = {pivot, end, rest?, node?, cubes}`:

| Field | Meaning |
| --- | --- |
| `pivot` | `[x, y, z]`: where the part turns, tilts and swings, and hangs from its parent. |
| `end` | `[x, y, z]`: the far end of its bone, where its handle is (the hand of an arm, the top of a head). |
| `rest` | `[rx, ry, rz]` degrees, absent 0: the part's orientation before any pose, about its pivot, **relative to its parent** (a part without one stands as its parent stands): the matrix `Rz(rz) · Ry(ry) · Rx(rx)` (X applied first), each positive angle counter-clockwise seen from the positive end of its axis. `pivot`, `end` and the cubes are given in the model's space before any rest. |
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

**A pose**, the object's `_stykBox = {facing?, roll?, steps?, parts?: {"<segment id>": {turn?, tilt?, offset?}}}`, angles in
degrees, an absent value 0:

| Field | Meaning |
| --- | --- |
| `facing` | The whole figure's turn about the upright axis: at 0 the front faces the viewer; positive turns the front toward the viewer's right, so at 90 the character is seen from its right side. |
| `roll` | The whole figure's turn in the picture plane about its origin, made after everything else: positive turns it clockwise as the viewer sees it, the way a figure's stored angles turn (a figure facing right, rolled −90, lies on its back). Made before the pose's mirror, as the facing is, so a pose drawn mirrored rolls the other way. Never rounded to a view, and tweened. |
| `steps` | 8 or 16, in place of the figure's. |
| `parts` | By segment id (a whole number from 1 to 65,535 written plainly), in ascending order: `turn` adds to the turn of everything above the part; `tilt` is the part's own, positive raising its front; `offset` `[x, y]` moves the part as a whole from where its pivot falls ([below](#a-part-moved-from-where-it-hangs)). |

Values are stored as given; facing, turns and tilts are rounded to a view when evaluated (`boxes::step_index`: the
nearest step, a half away from zero, wrapped into `0..steps`), so changing the step count never invalidates a key. A box
pose on a figure that is not a box figure is kept and not used. A build that does not know the roll keeps it (the store
keeps every field) and draws the parts of a rolled figure swung by it about their own pivots; one that does not know an
offset keeps it too and draws the part where it hangs.

<a id="a-part-moved-from-where-it-hangs"></a>**A part's offset** is how far the pose moves the part from where its pivot falls,
in the picture: `[x, y]` in **texels of the model**, x to the viewer's right and y up as the figure stands upright and
unmirrored, each within `MAX_OFFSET` (10,000 texels) and finite. It is in the figure's own frame, not the screen's: it is drawn
`k` scene units a texel (the figure's unit times the pose's scale, so a figure scaled, or a shape given another unit, keeps
the pose), mirrored when the pose is, and rolled with the figure, so a figure flipped or rolled keeps the pose it had. It is
not turned by the facing or by any part's turn, tilt or swing: it moves the part in the picture plane, the same way whatever
the views. Everything that hangs from the part moves with it (an arm pulled away from the shoulder brings its hand and what the
hand holds; a body shifted over its legs brings its head and arms, and the legs stay). It is a move in the picture, not in
depth: which faces show, every depth and every rest direction are the unmoved part's, so a part moved and not swung is still at
rest; only where its picture now overlaps another part's does the order of the two follow ([The order](#the-order-of-faces-and-parts)).

**The box model** is the JSON a reader of game art hands to the engine when a character is made: the stored form of
the parts before they are segments.

```json
{ "version": 1, "name": "Zombie", "texture": {"w": 64, "h": 64}, "steps": 8,
  "parts": [ { "id": "body", "name": "Body", "parent": null,
               "pivot": [0, 0, 0], "end": [0, 12, 0], "rest": [0, 0, 0],
               "cubes": [ { "origin": [-4, 0, -2], "size": [8, 12, 4], "uv": [16, 16] } ] },
             { "id": "rightHand", "name": "Right hand", "parent": "rightArm", "node": true,
               "pivot": [-6, 0, 0], "end": [-6, 0, 0], "cubes": [] } ] }
```

`id` is unique and not empty; `name` is shown (absent: the id); `parent` names a part before it, or is `null` (or
absent) for one that hangs from the root, so parts come parent before child and cannot form a ring; the model's `inherit`
(absent false) is the figure's, and so is its `item` mark; its `facing` (degrees, absent 0; 90 for a long animal) is the view
a figure made from it is first seen in, which the interface hands to `insertBoxFigure` (the engine does not read it from the
model). Everything else a
part holds is exactly what its segment stores in `_stykBox`. `boxes::parse_model` reads it into `Model` (the parts as
`Part`s, the same type a figure's segments hold) or refuses it with the reason. `boxes::figure_from_model` makes a
figure's definition of one: part `i` is segment `i + 1`, hanging from its parent's segment, stacked in the model's
order; a part with cubes is an image segment drawing the texture, a node an invisible line; each segment's `_stykBox` is
its part's record without `id`, `name` and `parent`, every other field kept; its stored angle and length are its
rest direction and handle seen from the front. `Model::rest_angles(pose, k, mirror)` gives the angles of a pose with
every part at rest. `insertBoxFigure` ([below](#commands)) inserts such a figure into a document.

## Typed views

### The figure

`BoxFigure` (`Figure::box_figure`): `version`, `unit`, `steps`, `texture`, and what the parts need worked out once:

- `order`: the segments that are parts, every parent before its children (the figure's plan is breadth first from
  the root, so its order, filtered, is that order);
- `parent`: for each part in `order`, the position of its parent part in `order`, or `u32::MAX` at the root;
- `cube_start`: where each part's cubes start in the ink list, one more entry than parts;
- `asset`: the image asset (`Segment::asset`) every part with cubes draws, the figure's texture;
- `position`: by segment index, the segment's position in `order` (`u32::MAX` for a segment that is not a part);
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

`Pose` (`Object::box_pose`): `facing`, `roll`, `steps` (`None`: the figure's; `Pose::steps_in`), `parts` (a `BTreeMap`
by segment id of `PartPose {turn, tilt, offset}`; `Pose::part` answers zero for a part it does not name). `Pose::same_views` says
whether two poses show every part in the same views (an offset changes none), `Pose::tweens_from` whether a pose differs from
another in what tweens (the roll, an offset), and `boxes::write_tweened` writes that into a stored record.

### Ink

Which faces have any ink needs the decoded texture, which the loader never holds (pictures are decoded on the
workers). `BoxFigure::resolve_ink(segments, size, alpha)` is the hook a decode calls with the picture's size and a
pixel's alpha: a face has ink when a pixel whose centre lies in its picture is not transparent (a picture finer than
the texture is scaled). It is worked out once per definition and shared by every view of it (a style overlay
included); `BoxFigure::ink()` answers it after, `Ink::faces(figure, position, cube)` one cube's mask of `Face::bit`s.
Until a decode has called it, every face counts as inked: a face without ink draws nothing either way, so ink only
saves records. The hook is called where a picture of the document is decoded for the atlas
(`assets::decode_image`, through `boxes::resolve_ink_of`, on whichever thread decodes: the workers, an export, the CPU
rasterizer), for every box figure whose texture the picture is. A definition read again later (an edited figure) has no
ink until its picture is decoded again, and draws every face meanwhile.

## What is left out

A figure's boxes are left out, and noted as `figure <id>: its boxes are left out: <reason>`, when:

- `_styk.box` is not a record, is of another version, or its `unit`, `steps`, `texture` or `inherit` are not as above;
- a segment has `_stykBox` and the figure has no `_styk.box`, or a `_stykBox` is not a record;
- a part's `pivot`, `end`, `rest` or a cube's `origin`, `size`, `rotation`, `pivot` or `uv` are not finite numbers in
  range, a size is negative, `mirror` or `node` is not true or false, `layer` is not 0 or 1, or `uv` is neither form;
- a node has cubes or an end apart from its pivot; a cube of layer 1 has no cube of layer 0 before it;
- a picture of a face that covers texels lies outside the texture;
- a part's segment hangs from a segment that is not there, or from a ring of segments;
- a part with cubes is not an image segment, or names another picture than the other parts;
- the figure has no part, or more parts or cubes than the limits.

A pose's box is left out, noted as `object <uid>: its box pose is left out: <reason>`, when it is not a record, its
`facing`, its `roll`, a `turn` or a `tilt` is not a finite number, an `offset` is not two finite numbers within `MAX_OFFSET`,
`steps` is not 8 or 16, `parts` is not a record, an entry is not a record, a key is not a segment id written plainly, or it names
more parts than the limit. `null` is no box pose and nothing to note. (A damaged offset leaves out the whole box pose, as a
damaged turn does: reading mends nothing.)

## Limits

Stated in `styk_eval::boxes`:

| Limit | Value |
| --- | --- |
| Parts of a figure or a model (`MAX_PARTS`), and entries of a pose | 256 |
| Cubes of one part (`MAX_CUBES_PER_PART`) | 64 |
| Cubes of a figure (`MAX_CUBES`) | 1,024 |
| Texture side in texels (`MAX_TEXTURE`) | 1,024 |
| Distance of a coordinate or size from 0 (`MAX_COORDINATE`) | 100,000 texels |
| A part's offset along either axis (`MAX_OFFSET`) | 10,000 texels |

The game's own shapes stay well inside them: the largest has 39 bones, a bone at most 7 cubes, a geometry at most 39
cubes, and the largest texture is 256 texels a side.

## Evaluation

A pose of a box figure is evaluated part by part, parent before child, by `geometry::build_object` with the helpers of
`styk_eval::boxes`. Everything below is in texels of the model about a part's pivot, drawn `k = unit × the pose's scale`
scene units a texel, mirrored when the pose is (`image_text_flags`).

**A part carries what hangs from it.** A part's own view (`boxes::View::of`) is its turn and its tilt in whole steps of
the pose's step count, each rounded to a step (`step_index`). In its parent's frame the part is its rest, tilted (a positive
tilt raises its front), then turned about the parent's upright axis: `local = Ry(turn) · Rx(−tilt) · rest`
(`boxes::orientation`). What it is seen in is its parent's orientation times that, `O = O_parent · local`, down from the
root, which is the figure turned by its facing, `Ry(facing)` (after the orientation of the part a figure is held by, when it
inherits one: [below](#joins)). So rest, turn and tilt all pass down the chain: a mane with no rest of its own leans with
the neck it hangs from, and tilting a body tilts its head and arms. A point of a part is placed by turning it about the
part's pivot by `local`, then about its parent's pivot by the parent's, up to the root. `O` takes the model to the view:
X to the viewer's right, Y up, Z toward the viewer (larger is nearer). The view is flat: no perspective.

**Exact views** (`boxes::Orientation`). An orientation is kept as a turn about the upright axis, in sixteenths of a turn,
made after everything else: `O = Ry(turn) · before`. While no part above has a rest or a tilt, `before` is nothing and turns
add up as whole steps, so `O` comes from the table of sines (`step_trig`: a quarter turn and its multiples exact, the
others `styk-math`'s) whatever the number of parts that turned it, and a face seen edge-on has no area. Below a rest or a
tilt, orientations are products of matrices. `Orientation::carry` is the one place a part's orientation is made: the
geometry, `boxes::locate` and the walks behind `rest_angles` call it.

**The roll.** The pose's roll is a turn about the view's own axis made after everything else, `Rz(−roll)` (`boxes::roll_trig`:
a quarter turn and its multiples exact, the others `styk-math`'s), and the root carries it to every part
(`Orientation::roll`, composed with what a held figure inherits). It is kept apart from the orientation's matrix: which
faces point at the viewer is worked out from the view's X and Y, so the matrix stays the unrolled one and the faces, their
order and every depth are the upright figure's bit for bit. The roll enters in two places only: where a part's points are
placed (`Picture::rolled`, the picture's `linear` turned, the root's included), and the direction its bone is drawn in
(`Orientation::seen`, the matrix rolled), which its rest direction is measured in. So a figure rolled by a quarter turn is
the upright figure's picture turned about its origin by a quarter turn: the parts that hang from the root (a body and two
legs) stay together, and a part at rest stays at rest, its rest direction turned with it.

**Where a part starts.** A part hangs from its parent part (the closest part above its segment) at its pivot: it starts
where its pivot falls under its parent's orientation and swing, `start = parent.start + parent.linear · (O_parent ·
(pivot − parent.pivot)).xy`, so a shoulder moves when the body turns, and its depth is `parent.depth + (O_parent · (pivot −
parent.pivot)).z`. A part that hangs from the root is placed by the **model's origin** (the figure's centre of weight) at
the object's root, turned by the facing and rolled by the roll. A part with an offset starts that much further, drawn
through the figure's root picture (`Picture::root`, `Picture::shift`: `k` scene units a texel, mirrored and rolled with the
figure), `start += root.linear · offset`; a part without one is placed exactly as before, nothing added. What hangs from it is
placed from its picture, so it moves with it; its depth is not changed. Starts are rounded to `f32` as joints are, and the
segment's row says where it starts (`START`).

**A swing.** The stored angle of a part's segment is the app's ordinary angle: a handle drag, inverse kinematics, a flip
and a tween keep working on it. Its **rest direction** in a view (`boxes::rest`) is the direction its bone `end −
pivot` is drawn in with no swing under its whole orientation with the roll (`Orientation::seen`, `R`),
`(k·m·(R·b).x, −k·(R·b).y)` with `m` −1 when mirrored; its **swing** is the stored angle minus the rest direction's angle,
a turn in the picture plane that takes the rest direction onto the stored angle.
The part is drawn with `linear = S(swing) · diag(k·m, −k) · Rz(−roll)` (`boxes::Picture`, `Picture::rolled`). A bone that has no direction in the
picture (it points at the viewer, or it has no length) takes the direction of the model's axis most across it (up, then
the character's left, then its front), so its swing is still defined. Rest angles are worked out with `styk-math`: a
command that changes a view keeps a pose's swings with them (`boxes::rest_angles(figure, pose, scale, mirror, out)`,
by segment index, 0 for a segment that is not a part; `boxes::rest_of` for one part).

**The joint.** A part's handle is along its stored angle at the length its bone is drawn, but at least `LEVER` (0.4) of
the bone's full length: a bone seen end-on is still grabbed, and its handle turns with its angle without a jump. Its
segment's length is that handle length, its bend 0; the stored length and bend of a part are not drawn. A node's joint
is its start.

**Between keys.** Facing, turns, tilts and steps are held (the earlier key's `_stykBox`); the roll tweens as an angle does,
in degrees the shorter way round (the earlier key's value unwrapped beside each other key's, `Sampler::degrees`; keys of one
roll keep it exactly as stored), each part's offset tweens as a position does (`Sampler::value`, `eval::tweened_offsets`; a key
without one at none; keys of one offset keep it exactly as stored), and the pose on show is the earlier key's with those. What else tweens is each part's
swing. When the keys an interval reads are seen in different views or rolls, the typed tween (`eval::tween_object`, whose
angles the record tween writes) tweens each key's angles less that key's rest angles, then adds the rest angles of the view
on show (its roll tweened). So a part keyed in two views never sweeps through the difference of its two rest directions: a
head pointing forward, at rest facing right and at rest facing left, is at rest in every frame between, and a figure keyed
standing and lying down falls with every part at rest. Keys seen in the same views and roll tween their angles as any
figure's do; an offset changes no view (`Pose::same_views`), so keys that differ only in where a part is moved tween their
angles as they are. The record tween writes the tweened roll and offsets into the held `_stykBox` (`boxes::write_tweened`: an
entry the earlier key lacks goes in its place among the parts), every other field of it kept, and so does the tween gesture
(`beginTween`).

<a id="the-order-of-faces-and-parts"></a>**The order of the parts.** A box figure is drawn with the painter's rule, no depth
buffer: back to front, as a depth test would show it wherever an order can (`boxes::order_parts`, [Drawing](#drawing) for
the faces within a part). Each box is a `boxes::Solid`: its centre and half-edges, x and y where the scene draws them (the
part's swing, offset, roll, scale and mirror included), z its depth, and the outline of its picture. Two boxes whose
pictures overlap are put one behind the other (`boxes::in_front`):

- **Apart.** Two convex solids that do not pass through each other are exact this way round: along every line of sight
  through the overlap one lies wholly in front of the other, and the same one along every line (were it the other way along
  another line, the solids would meet between the two). So one point of the overlap decides: the one whose surface nearest
  the viewer is nearer there, or, before anything else, the one whose depths all lie in front of the other's.
- **Passing through each other** (arms crossed through a robe, a saddle sunk into a back, a limb swung across a body in the
  picture): no order of the two is right everywhere. Their faces pointing at the viewer tile their pictures and over the
  overlap of a face of each the difference of their depths is linear, so the overlap can be split exactly where each is
  nearer and the order right over more of it taken (whether two boxes pass through each other is a separating plane along
  two of their edges: a face of one, or an edge of each). A box inside another (a body inside a coat) is behind it
  everywhere.
- **Touching** (a head on a body, two legs side by side, a leg flush against a body's side): pictures that overlap by no
  more than a billionth of their reach across any side give no order, and the guess (below) orders them, so a pair that only
  touches never changes order from one frame to the next by which number rounded larger.

Every frame the parts are ordered from these pairs, each judged at **one point** of both pictures (one box's centre inside the
other's picture, else the centroid of the overlap, the same however the picture is turned and rounded): exact for boxes apart,
and for boxes that pass through each other the one nearer there taken (limbs swung across a body pass through it in nearly
every frame of a walk, where the exact split cost more than the rest of the frame). Each part is drawn after every part whose
boxes are behind its own where their pictures overlap. Where the boxes of two parts disagree (one arm in front of a robe, the
other behind it: a part is one drawn item, so the robe cannot go between them), every pair of the two is judged again
exactly, and only the pairs whose two boxes are each the front one of their part where they were judged count: the order
right over more of what shows is taken. A part a pinned limb slid up into what it hangs from ([Inverse
kinematics](#inverse-kinematics)) passes through that part, so their order is set, not judged: it is drawn just behind it
(its parent part, or for a part hanging from the root the first part there that carries others, the trunk), so a leg going up
into the body in a crouch disappears into it (`ik::boxes::behind_what_they_slid_into`, which also gives it a centre depth just
behind, so the guess and picking agree). A topological order does the rest, the **guess** (the depth of each part's centre,
farther first, then the figure's own stacking) choosing among parts that are free and breaking a circle (three boxes can each
be in front of the next: no order is right; the guess's first is drawn first). Every number in it is a sum, product or
quotient, so every platform decides alike, once, in `styk-eval`: both renderers draw the same list. Pairs are tested only where
the pictures' bounds overlap, at most `MAX_ORDER_TESTS` (4,096) a figure a frame, past which the guess stands. The parts take
the figure's own stacking values, sorted, the front part the highest, so a part stacks with the figure's other segments as it
did. A part whose stacking the pose sets (its style's `zIndex`) keeps it.

The order is worked out each frame from where the parts are drawn: a swing or an offset moves a part in the picture, which
changes what it overlaps, and so the order (an arm swung in front of a body at a three-quarter view). What a swing cannot
change is kept ([Drawing](#drawing)). Measured against a depth test over the sample pack's looks at rest in every view
(`styk boxsheet --depth-check`, [below](#judging-a-model-styk-boxsheet)), what is still drawn otherwise is where boxes pass
through each other or parts would have to interleave; drawing every face on its own would leave a little over half of it,
the faces that pass through each other, which no order of whole faces can draw.

**What the geometry keeps** (`ObjectGeometry::boxes`, by position in `order`, `boxes::PartGeometry`): each part's own
view, its orientation (its roll with it), rest direction (rolled), picture, the depth of its pivot from the root, of its
bone's end (where a figure joined to it hangs) and of its centre (the guess of the order), and whether a pinned limb slid it up into what it
hangs from (`slid_in`, which sets its order): what joins and the commands read. `boxes::locate(figure, pose, held, index)` finds the
same orientation and depths along one part's chain without placing anything (the frame's order of joined figures uses it).
A part's item is an image item flagged `ITEM_BOX`; `geometry::box_picture(scene, figure, item)` draws it with its
orientation from its object's geometry (`faces.0` is `OWN_GEOMETRY`) or, for movieclip content, from `Scene::box_orients`
(`faces.0` its index there; a movieclip keeps the orientation of each part it places), and with the start, angle, scale and
mirror the item carries. A clip keeps the unrolled orientation: a rolled figure's stored angles carry its roll, and a swing
measured from the unrolled rest direction places the part as the rolled one does.

## Drawing

Each part with cubes is drawn by the encoder (`drawlist`, `Ctx::box_faces`) as one `K_IMAGE | F_FACE` record per face
that points at the viewer and has ink ([rendering.md](rendering.md), styk-draw `F_FACE`):

- **Faces pointing at the viewer** (`boxes::facing_faces`): a face whose outward normal has a depth above 0 under the
  part's orientation; a face seen edge-on has no area and is left out. The bottom's picture lies on it mirrored (as the
  game's layout places it), so its winding is the other way round.
- **Back to front** (`boxes::part_faces`, `boxes::face_order`). The faces of a part are ordered face by face as the parts
  are ([The order of the parts](#the-order-of-faces-and-parts)): each face a flat solid, a face behind another where their
  pictures overlap drawn first, the guess the depth of each face's centre, farther first, then the order of the cubes and of
  the faces; a second layer's face right after the face under it (they lie at the same place). Faces rather than whole
  boxes, because a part's boxes often pass through each other (a muzzle into a head, a horn through a skull), where a face of
  each can still be ordered. A coat around a body (a moss shell on a back, a fleece over a chest) shows its own nearer side.
  A part with one cube of layer 0 needs no order: the faces of one cube that point at the viewer never overlap. The order is
  worked out in the part's own view, so a swing, an offset, the roll, the scale and the mirror, which move its boxes together
  in the picture, cannot change it: it is kept with the part (`Part::orders`, `boxes::KeptOrders`) for each orientation it is
  seen in, up to `KEPT_ORDERS` (64) of them, and released with it; past that it is worked out each time.
- **Shared corners** (`boxes::face_quads`): every face of a cube is written from the one corner they all have (on each
  axis, the side whose face points at the viewer), with the cube's three edges from it as `f32` vectors. A corner two
  faces share is then the same `f32` sum in both records, so they meet without a gap or a line and nothing is drawn
  twice. A second layer has the corners of the cube under it and the same faces pointing at the viewer, so it covers
  exactly what that cube covers, only where its picture has ink.
- **The record.** `c` names the whole texture's atlas rectangle; `paint` names a row of the object's paints with the
  face's rectangle in pixels of the picture as the atlas holds it (texels scaled by the atlas size over the texture size),
  a reversed pair where the picture is flipped. Rows are the object's own (an object's tables are merged into the list
  as they are); one row a face record. White in the item's opacity, an onion skin's tint with `F_TINT`, never smoothed:
  no shading, no tint, nothing larger than the part.
- **Everything else is a picture's.** Opacity and isolation groups, the object's scale and mirror, onion skins, effects,
  the encoding kept for an object whose build was kept and the list written over the one before last
  (`encode_composed_shared`) treat face records as the image records they are. An SVG export draws a frame holding any
  as one picture ([image-exports.md](../image-exports.md)).

A document without box figures is evaluated, built and drawn byte for byte as before: nothing above runs for a figure
that is not a box figure, and its tween's arithmetic is unchanged.

## Joins

A figure is joined to a box figure with the app's ordinary Join ([FIGURE-JOINING.md](../FIGURE-JOINING.md)): its
origin goes to a handle of the box figure, any part's handle. A node part (a hand) is a handle that exists for this: its
joint is its start, where its pivot falls, so what is joined to it stays at the hand in every view. It is a place to join
to, not a joint a person poses: a node part reads as **static** whatever its stored bits say, decided from `_stykBox.node`
when the definition is read (`styk_eval::load`, `styk_edit::pose::is_static`, `isStatic` in `src/pivot/read-view.mjs`), so a
figure made before the rule reads the same and nothing is written. While posing it shows no handle, so a press at the end of
the part it hangs from (where a player's hand is) takes that part and swings it, the hand and what it holds with it; posing
the hand itself does nothing. The Join tool offers it as a target as any static joint, and a Library item dropped on the end
of the part a hand hangs from is held in the hand (`holderAt` in `src/blocks/characters.mjs`). IK treats it as artwork of the
part it hangs from. Nothing is stored
beyond the ordinary join; what follows is worked out when a frame is evaluated and built.

**Where it starts.** At the handle's joint as the pose evaluates it (`ObjectGeometry::joint`), in every view: a hand moves
with the arm's swing, its offset, the body's turn and every rest, turn, tilt and offset above it, and the held figure with it
(a sword in a hand pulled away from the shoulder stays in the hand). Chains work as
any joins do: a figure joined to a joined figure is built after it.

**In front or behind** (`eval::apply_box_holds`). A figure joined to a part of a box figure is drawn just in front of its
holder when the end of that part (`boxes::Located::end_depth`, the hand for a node) is nearer the viewer than the
holder's root, the model's origin on its upright axis, and just behind it when farther. Level with the axis (a hand at the
side seen from the front or the back), a held box figure goes the way its first part points (a sword held forward is in
front seen from the front and behind seen from the back); anything else level is in front. Figures one holder holds are
ordered among themselves farther first, then as their key lists them, and a held figure brings what it holds with it, so a
sword in the hand of a rider on a horse stays with the rider. A held stick figure (a rider, a figure carried) follows the
same rule; what a stick figure holds keeps the order its key gives, as it always did.

It is a step of the frame's evaluation, after `eval::apply_layer_order`: that groups the objects by layer, back to front,
and sorts each group by stacking order (`_stykZIndex`), stably; then a held figure moves next to its holder only while
both are on the same layer with the same stacking order. Moving it there keeps both sorts, and a person who wants a held
figure always in front or always behind gives it another stacking order (the inspector's Order), which wins. The frame's
draw order is what the geometry splices, the encoder draws and both pickers walk, so drawing and picking agree. The frame
the stage shows while editing is ordered the same way (`styk_edit::shown`, after the edit frame is read), so editing,
playback and export agree, and the interface lays its joints out in that order ([What the interface reads](#what-the-interface-reads)). It is
never stored: a key keeps the order a person gave it. A document without a box figure never runs it (`Prepared` knows
when it is made), and a frame without a figure joined to a box figure is left exactly as it was (one pass over the
objects' joins finds none).

**Inherited orientation.** A box figure whose `_styk.box` has `inherit: true` (an item's has) takes the orientation of the
part it is joined to (`PartGeometry::orientation`, the part's whole orientation: its rest, turn and tilt and everything
above it) and turns by its own facing within it: its root is `O_part · Ry(facing)` (`boxes::root_of`). So a sword in a hand
turns with the arm's view, its tilt included, and a person still turns it in the hand with its own facing and swings it
with its handle. The part's orientation carries its holder's roll, and the held figure's own roll is made after it: a
sword in the hand of a figure lying down lies with it, and stays in the hand while the figure rolls. Joined to a stick
figure, or to nothing, or not asking to inherit, a box figure has only its own facing and roll. The mirror of the pose is
each figure's own: a held item is drawn mirrored when its own pose is.

The geometry builds a held figure after its holder (joins are built level by level) and reads the part's orientation from
the holder's built geometry. A build kept for the next frame (`BuildMemory`) is reused only when the orientation it
inherited is the one it inherited then, as well as its object, figure and root: a hand that turns about its own pivot does
not move, and the item in it is built again all the same. `boxes::locate` finds the same orientation and depths along one
part's chain without placing anything, which is what the frame's order uses; both make a part's orientation with
`boxes::Orientation::carry`, and a test holds them equal at every view.

**Between keys.** An item's turn holds as every turn does, and its holder's views hold. Its swing tweens from the rest
direction its hand gave it at each key (`boxes::rest_angles_held` under the orientation the holder's part had at that key,
`eval::held_in`), laid on the rest direction the hand gives it on show (its holder's views held, its holder's roll tweened
as the holder's own tween turns it). So an item never sweeps through the difference of its rest directions when its holder
turned or rolled between two keys: a sword raised in a hand that faces right at one key and the viewer at the next swings
from one key's swing to the other's. Only a figure that inherits and is joined does this, at the cost of locating its hand
at each key the interval reads.

## Inverse kinematics

A controller on a part works as on a stick figure ([inverse-kinematics.md](../inverse-kinematics.md),
[rigs-ik.md](rigs-ik.md)): switched on, it pins the part's handle where it is drawn and nothing moves; pinned, the solve
derives the part's stored angle (and its chain's), and how far the chain slides along itself, so that the handle is on the pin;
dragged, a pinned handle moves its pin anywhere and the limb follows, an unpinned one is solved to the pointer and baked. What
differs is where the solver finds the limb, which is where the geometry draws it, not where stored lengths would put it, and
that a limb of rigid parts reaches its pin by moving as a whole:

- **A part is placed as it is drawn.** The solver places a part with `boxes::place`, the function the geometry draws it with: it
  starts where its pivot falls under the part it hangs from (or under its figure's root, at the joint the figure hangs from),
  moved by its offset and its slide, and its joint is its handle, `Rest::handle` along its stored angle. Its segment's stored length is not
  read. What a pose fixes of each part for a solve (its orientation, rest direction and offset, none of which an angle changes)
  is `ik::boxes::Boxes`, made once per solve (`Boxes::of` for one figure; a joined assembly adds each box figure of it at its
  place in the temporary skeleton, its root at the joint it is joined to, an inheriting figure under the orientation its hand
  gives it: `ik::boxes::held`, as `boxes::locate` finds it).
- **A chain moves along the links its parts have** (`Boxes::links`). A part's link to a part hanging from it is that part's pivot
  as its picture places it, a rigid arm that turns with the part's angle; its link to anything else, and the last part's, is its
  handle. What no angle of the chain turns (a later part's offset, where a figure held at a joint starts) is taken off the
  target, so the solver's points are the links added up from where the first part starts. After the solve each part's angle
  turns as far as its link did. A part does not stretch: a chain holding one is solved without it.
- **A pinned end is exactly on its pin: the limb moves as a whole.** A part is rigid, so what a chain's angles cannot reach of its
  pin is taken by a **slide** of its first part along the line from where it hangs toward the pin, as block characters rigged in
  3D programs keep a foot planted (`ik::boxes::slide`). One part swings to point from where it hangs at the pin (a chain of one
  is a direction) and slides by how far the pin is from there less its length: negative, the limb is pushed up into what it hangs
  from (a crouch: a leg may disappear into the body), positive, it is pulled out. A chain of several parts (a thigh and a shin, a
  tail) bends first, as any chain, its side chosen or continued (Both), and only what the bend cannot reach is taken by a slide
  of its first part. Sliding in has no limit; sliding out is limited to the controller's **Reach**, a share of that part's length
  (its link in the solve: a single part's handle, a thigh's length to the shin's pivot), `reach` in `_stykIK[handle]`, from 0
  (the limb never leaves its hip) to `ik::boxes::MAX_REACH` (1, its whole length), `DEFAULT_REACH` (a quarter: a walk's and a
  jump's feet stay planted and the legs do not visibly leave the body) when it stores none or anything else. Past its Reach the
  limb is at its limit, pointing at the pin, its end short of it; crossing that edge neither flips nor jumps. Everything the part
  carries moves with it; no angle changes. A skeleton without box figures never slides. A part slid in is drawn behind what it
  slid into ([The order of the parts](#evaluation)); with no depth test a flat part cannot be cut where it enters, so a limb slid
  in while it lies across the body (an arm reaching over the chest) goes behind the body as a whole.
- **The slide is the solver's, not the pose's.** It is worked out on every frame as the angles are, so a crouch tweened between
  two keys keeps the feet on their pins at every tick, not only on the keys, and every export draws the same. It is in texels of
  the figure's own frame (`Solution::slides`, by segment: `Picture::unshift` of the figure's root picture) and is added on top of
  the part's offset (`ik::boxes::slid`) where the geometry places the part and where the solver does, so both agree to the bit;
  a person's own offset (the base handle, Position) stays what it was. Across joined figures the assembly scatters each figure's
  slides back with its angles. When the limb is let go of (IK switched off, its pin released, or its chain changed), its slide is
  baked into the part's stored offset with the angles (`styk_edit::ik::bake_slides`, in `setNodeIK`), so nothing moves.
  Dragging an unpinned limb by its end (a posing tool) swings it and does not slide it.
- **The default chain of a part is its limb** (`ik::boxes::limb`): the part and each part above it that carries nothing else, so
  a leg or an arm drives itself and never swings the body it hangs from, a hand at the end of an arm takes the arm, and a thigh
  and a shin, or a tail, go together. A longer chain is chosen in the inspector as for any figure (`maxLength`).
- **What cannot apply is not offered.** `getIKSettings` answers `canStretch: false` for a chain holding a part, `canBend`
  false while the chain is one part, and its `reach` (the share the solve uses) and `maxReach`; the inspector's IK section leaves
  out Stretch and the bend side and shows Reach as a percentage in Stretch's place (`src/ik-view.mjs`). `setNodeIK` refuses what
  cannot apply: `allowStretch: true` with `errors.boxFigures.aPartCannotStretch`, a side for a chain of one part with
  `errors.boxFigures.aSinglePartHasNoBend`, a `reach` that is not a number from 0 to `MAX_REACH` with
  `errors.boxFigures.reachIsAShareOfThePart`, and a `reach` for a chain without parts with
  `errors.boxFigures.onlyAPartHasAReach`. A stretch a document already stores is ignored on a box chain, and a Reach on any other.
- **Captures read the same limb.** Switching IK on, pinning, a chain changed and a motion path read a chain holding parts as the
  solver moves it (`ik::box_limb`, `Assembly::box_limb`) for its bend reference, so the solve continues from the limb it sees. A
  slide moves a whole chain without turning it, so a reference read without it is the same.

A skeleton without box figures carries no `Boxes` and is solved with exactly the arithmetic it had (the recorded IK fixtures
and parity hold it). Not done: a box figure with rig relationships is solved through its rig, which places its parts as stick
segments.

## Items

An item is a box figure made from a flat picture (`src/game-art/item-shapes.mjs`, `itemShape(picture, {kind, grip,
name})`): one part one texel deep, marked `item: true` and `inherit: true`, and a node at its tip.

- **The part is the picture cut into slabs** (`slabsOf`): each column's runs of texels with ink, side by side columns
  with the same run joined into one box, every slab one texel deep and centred on the picture's plane. A picture whose
  ink is one rectangle (a block) is one box. Over 64 slabs (the cubes a part may have), the columns are taken two at a
  time, then four, until it fits. The texture is the picture cropped to its ink, nothing added.
- **What each slab shows.** Its front is its piece of the picture; its back the same piece flipped (`size: [-w, h]`), the
  mirror image a sheet shows from behind; each edge the texels at that edge (the right edge, the character's right, the
  slab's first column; the left its last; the top its first row; the bottom its last). So every face shows the texels
  where it stands, as a picture cut out of a board one texel thick would, and nothing is shaded.
- **Edge-on.** Turned a quarter, the slabs' edges lie behind one another and the nearest of each row is drawn last
  (faces within a part are ordered by their own depths): the item is a line one texel wide in the colours of its outline,
  as tall as its ink, never nothing. Between, its sides show a strip under a texel wide beside each column, where that
  column stands. Its drawn width is never less than a texel at any view. (One box with the outline on its edges was tried
  first: at 45° its edge stood where the box ends, not where the ink is, and read as a second blade.)
- **The grip** is the model's origin and the part's pivot, so the item turns and swings about the hand: a tool at the
  lower left end of its handle (the inked texel nearest the picture's lower left corner, then a sixteenth of the picture
  along the diagonal while that is ink), a block and any other item at the middle of its ink. It is the figure's origin, an
  ordinary thing a person moves; `grip` overrides it.
- **The tip.** The part's bone runs from the grip to the inked texel farthest from it for a tool (its blade's tip), and
  straight up to the top of the ink for anything else; a node part sits there, a place to join another figure to.
- **A held block** is the same thing with a block's picture: a flat tile in the hand, one box.

A picture without ink, of an unknown kind or more than 1,024 texels a side is refused. The model is read by
`boxes::parse_model` and made a figure by `boxes::figure_from_model` as any box model; its `inherit` is written into the
figure's `_styk.box`. **A hand holds a tool by default.** The player shapes' hands, and every right or left hand the
game-art reader makes, have a rest of a quarter turn about the upright axis within the hand (`HAND_REST`, `[0, -90, 0]`, in
`src/game-art/shapes.mjs`; after the hand bone's own rest where the game gives one). So an item joined there with no facing
of its own lies as a held tool does: in the plane the arm swings in, its picture's right (a tool's blade, from the handle at
the lower left to the tip at the upper right) forward and up at the picture's own angle, edge-on seen from the front; out
of a right hand its picture faces out, out of a left hand its mirror side does. A mob whose standing pose raises its arms
(a zombie) holds the blade up along them. The item's own facing turns it from there. Checked with `styk boxsheet --hold` at
sixteen views for the player, a zombie and a skeleton holding a sword and a pickaxe, and a block held at its centre.

## What the interface reads

- **Handles**: a part's joint and its start, as for any segment (the segment row's `START`), so a box figure is posed by
  its handles today. The start is the part's **base**, where its pivot is drawn with its offset and everything above it: the
  point a person drags to move the part as a whole (`moveBoxPart`), while its joint (its end) is still dragged to swing it,
  about that base. `getBoxPose` gives both for each part (`base`, `end`) with the segment they belong to. The interface
  shows no base for the trunk (a part with no parent whose pivot is the model's origin, `_stykBox.pivot` all 0: its base is
  the figure's origin in every view) and draws a base that would cover another handle a little along its bone
  ([BLOCKS.md](../BLOCKS.md), "Moving a part").
- **Where a part's points are drawn**: `getBoxPose` gives each part's `orient`, its orientation as nine numbers row by row
  (`PartGeometry::orientation`'s matrix: a point of the model about the part's pivot to the view, X to the viewer's right, Y
  up, Z toward the viewer, before the roll), and `linear`, four numbers row by row (the part's `Picture::linear`: the view's X
  and Y to the scene, with its swing and the figure's scale, mirror and roll in it), so a point `p` of the part is drawn at
  `base + linear · (orient · (p − pivot)).xy` and lies `(orient · (p − pivot)).z` texels toward the viewer from its pivot. The
  figure's own `orient` and `linear` are its root's (`boxes::root_of`: its facing after what a part holding it gives it, and
  `Picture::root`, unswung): what the parts at its root hang from and what an offset is drawn through. A change of view keeps
  every swing, so `linear` stays and a part's own turn or tilt changes only its `orient` (`Ry(turn) · Rx(−tilt) · rest` after
  its parent's): the interface works out where a point of a part lands in another view from these alone, without asking
  (src/blocks/box-grab.mjs, the D drag of [BLOCKS.md](../BLOCKS.md)).
- **Bounds** (`drawlist::app_bounds`, `vfx::layers::item_extent`, a follow camera's extent): a part covers its cubes'
  corners, not its picture laid along its segment.
- **Picking**: the artwork pick draws the figure's faces, so a click on a face selects the figure, and answers the part
  under the point too (`picking::box_part_at`: the part whose faces are under the point, with ink and pointing at the
  viewer, the one drawn in front of the figure's parts there, in the order of the parts above; `styk_export::pick::Hit::part`,
  `part` in the stage's `pick_artwork`): a click on a head selects the head. Where parts overlap it lists them all, the front
  one first (`picking::box_parts_at`,
  `Hit::parts`, `parts` in `pick_artwork`'s answer when there are two or more), so a click again reaches the part behind. `picking::pick_segment` finds the same part among the handles' segments.
- **Order**: a frame whose figures a box figure's hold reordered (`eval::apply_box_holds`) is drawn in that order; the
  session's geometry read sends it after the groups (`interface_geometry`) where it is not the record's, and the
  interface lays out and picks joints by it.

## Judging a model: `styk boxsheet`

`styk boxsheet <model.json> <texture.png> <out.png> [--steps 8|16] [--facing D] [--roll D] [--tween N] [--turn PART=D]
[--tilt PART=D] [--swing PART=D] [--offset PART=X,Y] [--tween-offset PART=X,Y] [--tween-back] [--walk N] [--columns N] [--zoom Z] [--cell T] [--document PATH] [--hold ITEM.json
ITEM.png PART] [--hold-facing D] [--hold-swing D] [--hold-unit U] [--held-by-stick] [--depth-check PATH [--truth PATH]]` draws a box model through the
engine's own evaluation, draw list and CPU rasterizer at every view, as one contact sheet: left to right, then top to
bottom, facing 0 then a step more each, turning the front toward the viewer's right. `--facing D`, repeated, draws those
views only; `--roll D`, repeated, draws them once for each roll (a row each with `--columns` the number of facings), the
figure rolled about its origin, which each cell is then centred on. `--walk N` draws N frames of a walk instead, each
`--swing` an amplitude; `--tween N` draws N frames of the engine's own tween between a key rolled the first `--roll` and
one rolled the last (a fall), each frame at its own tick. `--offset PART=X,Y` moves a part (texels, as stored); with `--tween`,
`--tween-offset PART=X,Y` is its offset at the second key and `--tween-back` adds a third key as the first, the frames spread
there and back (an arm stretching out and back). `--document` writes the document it drew, for `styk render` (the
GPU) or the app.
The model is read by `boxes::parse_model` and made a figure by `boxes::figure_from_model`, as the app will. `--hold`
joins an item (a box model as `item-shapes.mjs` makes one) to PART in each cell as Join joins it, at rest in the
orientation it inherits plus `--hold-swing`, its own facing `--hold-facing`, its texels `--hold-unit` of the model's;
`--held-by-stick` draws the model as an item a made-up stick figure holds. `--depth-check PATH` judges the order: the faces the
engine encodes are drawn once in the order it encodes them and once with a depth test (every pixel the nearest face there with
ink), one sample a pixel at its centre, so the two differ only where the order does, and a third time each face on its own
(`boxes::order_solids`), as if a part could be drawn in pieces; PATH gets each cell's pixels drawn otherwise by the engine's
order and by the free one, and how the parts' order was found (pairs ordered, parts interleaved, boxes crossing, circles), and
`--truth` the depth-tested sheet. Not with `--hold` or `--held-by-stick`.

## Speed

Measured by the `blocks-characters` workload ([PERFORMANCE.md](../PERFORMANCE.md)): 200 characters of twelve parts. Per
part a frame costs a view, a 3 × 3 product (two below a rest or a tilt, which carry down the chain), a rest direction
(an `atan2`, a `hypot`, a square root) and the stored angle's sine and cosine; the encoder reuses the picture the
geometry placed and adds, per cube, its faces' normals and four corners. A walk in one view costs its tween what any
figure's tween costs. A steady frame allocates nothing for box figures: the per-part geometry lives in the object's
buffers, which a build over the last reuses, and the order of the parts uses the thread's own lists, as do a walk's
orientations (at most 256) and the corners of a part with several cubes (at most 64): kept between frames, a few tens of
KiB a thread. A figure without a roll pays two comparisons a part for it; a rolled one, a rolled copy of each part's matrix
for its rest direction and a 2 × 2 product for its picture. A roll tweened works out each key's rest angles, as keys in
different views do, and a held item's tween locates its hand at each key it reads. A part moved from where it hangs costs a
2 × 2 product for its start; a tween whose keys move a part tweens two numbers for it and holds a copy of the earlier key's pose
with them, as a tweened roll does. A pose without offsets pays one comparison a part.

**The order** ([above](#the-order-of-faces-and-parts)) costs, each frame, a box of each part with cubes (its centre, three
half-edges and its outline), and for each pair of boxes of two parts whose pictures' bounds overlap a test of the overlap by
the outlines' sides, a point of both pictures (a centre inside the other picture, else the centroid of the one outline clipped
by the other) and the two surfaces nearest the viewer there: about twenty pairs a character a frame on the workload, whose
limbs swing across the body. The exact split of an overlap is worked out only where the boxes of two parts disagree; a part's
own face order once for each view it is seen in, then kept with the part. Measured 2026-11-15 by the engine tier
(`npm run perf -- engine --workload blocks-characters`: WebAssembly, one thread, the machine 45 to 62% busy with other work,
runs before and after interleaved), a frame took 3.5 to 3.75 ms before the order and 5.3 to 5.6 ms after, playback on one
thread 249 to 257 frames a second before and 155 to 160 after (an earlier form that split every overlap exactly took 9.2 ms).
In the app (`npm run perf -- run --workload blocks-characters --env gpu`), whose workers share a frame's work, the grades stay
as they were within the runs' noise: playback delivers 99.9% of frames, a scrub's frame is seen in 7.3 ms (95th percentile
7.0), a joint drag's in 9.6 ms; a click's selection took 101 ms against 96 (fair, the limit 100) and the frames while a file
opens 97 ms against 75, the machine busy throughout. A document without box figures runs none of it.

A drag of a part's base costs what a swing of it by its end costs: each pointer move is one `moveBoxPart` of the open
gesture, the same session call as a joint drag's `poseJoint` and as long (0.4 to 0.6 ms in the app), and one redraw; the
interface follows on the release (src/blocks/part-handles.mjs). Measured 2026-11-15 in headless Chrome on the development
machine, other work keeping it busy, 90 moves at 60 a second read from the app's own trace: on a player alone a base drag's
frames did 1.09 ms of interface work on average against 1.06 ms for a swing of the same leg, and on the `blocks-characters`
workload 0.84 to 1.35 ms against 0.72 to 1.22 ms for the same arm, the frames' 95th percentile 7.0 ms for both. Before,
every move also refreshed the whole interface (the inspector alone 5 to 6 ms) and drew the stage twice: 3.4 to 3.8 ms on
average, with 47 to 85 of about 370 frames over 16 ms.

Measured 2026-11-14 on the development machine (Ryzen 5 5500), which other work kept busy throughout. Natively on one
thread (`RAYON_NUM_THREADS=1 styk bench`, a release build without link-time optimisation, the texture not decoded so every
face counts as inked: 4,203 records a frame), before the encoder and the rest direction were made cheaper: evaluation and
geometry 2.3 to 2.5 ms a frame, the draw list 1.7 to 1.9 ms, where the same document with its box records taken out (plain
picture segments) took 1.2 to 1.4 and 0.34 to 0.38 ms. After, measured beside that plain document under heavy load, the box
document took 1.25 to 1.46 times its evaluation and 1.5 to 2.1 times its encoding (1.85 and 5.0 times before). The engine
tier (WebAssembly, one thread, the machine 64 to 99% busy): a frame 4.7 to 5.3 ms, 5.9 to 6.4 between keys (3,590 records
with ink known), against 1.2 to 1.4 ms for the busy scene's 3,200 plain segments. In the app every scenario of the workload
is graded good on the graphics card; without one, scrubbing and panning are fair (as the busy scene's scrubbing is).

## Commands

Session commands (`styk-edit/src/box_pose.rs`, listed in `src/engine/engine-commands.mjs`), each one history entry that
undoes and redoes; the pose commands run inside the gesture that is open, so a turn dragged across many views is one undo.
A command that names an `object` acts on that figure, which must be selected; without one, on the selected figure (or, for
`stepBoxTurn` without a segment and `setBoxSteps`, on every selected box figure). A box figure on a locked layer is refused.

| Command | What it does |
| --- | --- |
| `insertBoxFigure({model, picture, name?, at?, facing?, steps?, unit?, source?})` | A figure made from a box model (`parse_model`, `figure_from_model`) and its picture, standing at `at` (the canvas's centre by default) with every part at rest in its view (`Model::rest_angles`), on the active figure layer: the insertion `importFigure` makes (the range planner's validation and identities, one entry that keeps the definition). `unit` is scene units a texel (4 by default), `source` is stored as `_styk.box.source`, and a model's `item` and `inherit` flags go to `_styk.box`. Refused on a drawing or block layer. Answers the new figure's pose, selected. |
| `setBoxFacing({object?, facing})` | The figure's facing, degrees as given. |
| `setBoxPart({object?, segment, turn?, tilt?, offset?, swing?})` | A part's own turn and tilt (`segment` is its segment id), its offset `[x, y]` (texels as stored, each within `MAX_OFFSET`), and its swing: degrees in the picture from its rest direction in the view on show (after the turn and tilt given), as the app's angles turn (clockwise on the stage), what Properties' Angle types and drags. The swing is set as `resetBoxPart`'s `"swing"` sets 0: the stored angle becomes the rest angle plus the swing, the nearest way round, and what hangs from the part and what is joined to that turn with it. An absent value stays; one entry, or a step of the gesture open, so a dragged Angle is one undo. |
| `moveBoxPart({object?, segment, dx?, dy?})` | A part moved by a pointer's move: `dx`, `dy` scene units since the last call (absent 0). Its offset changes by that move as the figure's own frame has it, worked out through the figure's root picture (`Picture::unshift` of `Picture::root`: its roll, the roll of the part holding it for one that inherits, its mirror and `unit × scale`), so the part and what hangs from it follow the pointer exactly; each axis is held within `MAX_OFFSET`. Run between `beginDrag` and `commitDrag`, a drag is one undo. |
| `resetBoxPart({object?, segment?, what?})` | A part put back, or with no `segment` every part: `what` is `"offset"` (taken away), `"view"` (turn and tilt back to 0, every swing kept), `"swing"` (its stored angle back on its rest direction in the view on show, exactly, what hangs from it and what is joined to that turning with it as a drag of its handle turns them) or `"all"` (the three, the default). One entry; the facing and the roll are the figure's and stay. |
| `stepBoxTurn({object?, segment?, turn?, tilt?})` | Whole steps either way from the view on show (at most 64): the part's turn and tilt, or without a segment the facing. A stepped value lands on a whole step within half a turn of the front. |
| `setBoxSteps({object?, steps})` | The pose's own view count, 8 or 16; `null` gives it the figure's again. |
| `replaceBoxPicture({figure, picture, source?})` | A new skin for figure type `figure`, every instance drawing it; `source` replaces the stored one (none given: removed). |
| `boxFigureRecord({model, picture?, name?, facing?, steps?, unit?})` | A read (`SESSION_READS`): `{figure, object}`, the definition and pose `insertBoxFigure` would insert, without inserting anything or reading the document (`box_figure_record`, which the insertion uses too). The picture may be left out (the definition then names none): the skin dialog's preview gives it its own. |
| `replaceBoxModel({figure, model, picture?, source?})` | A new shape, with its skin (or the one it has, when the textures are the same size). A part takes the place of the old part of the same name (by segment id where names repeat) and keeps that segment's id, so figures joined to it, its effects and every pose's turn, tilt, offset and swing of it stay with it; a new part stands at rest; a figure joined to a part that is gone stays where it was drawn. The figure keeps its name, unit and settings. |

**A change of view keeps every swing.** Each pose command works out every segment's rest angle before and after with
`boxes::rest_angles` (the pose's scale and mirror) and moves each stored angle by the change of its own rest angle. So the
part whose view changed and every part whose view follows it keep their swings, whatever the evaluation's rule for what a
part carries; nothing here works out a rest direction itself. A part whose rest angle does not change keeps its angle
exactly: turning a figure whose bones all lie along the up axis changes no stored angle. A figure that inherits the
orientation of the part holding it (an item in a hand, [Joins](#joins)) has its rest angles worked out under that orientation
(`boxes::rest_angles_held`, the holder's part found by `boxes::locate`), and when a holder's view changes, every figure it holds
that inherits, through a chain of them too, keeps its swing the same way in the same entry (its own pose does not change). A
flip and a new shape (`replaceBoxModel`) work a held item out from the rest directions its hand gives it: before, and after
(a flip of its holder by the same command flipped with it, `box_pose::holder_orientation`; held by the hand that is the
mirror image of its own after such a flip, `box_pose::mirrored_hold`).

**The whole figure turned.** Every command that turns a whole figure moves each stored angle by the turn, as for any figure,
and for a box figure turns its roll by as much (`transform::turn_with_angles`, `box_pose::roll_with_angles`): rotate figure
(`rotateFigure`, what the inspector's Angle calls), `rotateSelection` about a point, the figure transform dragged on the
canvas (`transformFigureHandle`, the roll worked out from where the gesture began), `rotateFiguresInFrames`, the inspector's
Angle across frames (`setPoseProperty("rotation")`) and a figure joined to a branch that turns. So the figure turns as one
piece, every part keeping its swing, and nothing else of its pose changes. Clockwise on the canvas is a positive roll; a pose
drawn mirrored has its roll turned the other way. A figure that takes its orientation from the part holding it (an item in
a hand, `box_pose::inherits_holder`) is not rolled: the part's orientation carries its holder's roll, and its own turn is a
swing of it. Scaling (`scaleSelection`, `scaleFiguresInFrames`, the inspector's Scale) scales a box figure about its origin
and changes nothing of its pose. Reset pose stands a box figure upright again, its roll and its offsets taken away and every part at rest in
the views it has (facing, turns and tilts kept, as a flipped figure stays flipped), in the orientation its hand gives it when
it is held; across frames (`resetPoseInFrames`, the range plan's `reset_box`, `Editor::box_reset`) it does the same on each.

**Flip.** A horizontal flip (`mirrorFigure`, `mirrorSelection`, `mirrorFiguresInFrames`; `Editor::box_mirror`) of a box
figure turns it to face the other way instead of mirroring its pictures, which would mirror its skin: the facing, the roll
and every turn are negated, tilts kept, and each part takes the turn, tilt, offset (its x negated) and swing (negated) of its
mirror-image part, the
part whose pivot, end and rest are its own mirrored across X = 0 and whose parent is its parent's mirror image (a part on the
middle, or one without such a part, is its own; two nodes pair whatever their rests, which say how what they hold lies and
which a game gives both hands alike, `box_pose::twins`). What a part of the flipped figure holds is then held by that part's
mirror image (`Editor::mirrored_join`, the join's `target_handle_id` moved, whatever kind of figure is held), which the flip
gave the part's pose: a sword raised in the right hand is raised in the left, and the flipped picture is the mirror image. A symmetric shape then shows the mirror image of its picture (a figure
lying on its back, flipped, faces the other way still lying on its back), flipped twice it is as it was, and the mirror flag
(`image_text_flags`) is left as it was. A vertical flip is the same turned a half turn more (its roll `180 − roll`): the
mirror image across the other axis, its skin unmirrored; turned over twice it is as it was. A segment that is not a part is
reflected as a picture's is.

**The picture** crosses from the interface as its bytes, never as base64 text: a `Uint8Array` among a call's arguments is
`{"@bytes": i}` in its JSON and travels beside it (`EditSession.call_with_bytes`, `Session::call_with_bytes`,
`styk_edit::args::with_bytes`), and the document keeps it as the blob of a PNG data URL sharing those bytes, as it keeps the
pictures of a file it opened. A PNG data URL is taken too. The picture must be a PNG the size of the texture or a whole
multiple of it, the same on both sides, at most 8,192 pixels a side.

**What the interface reads.** `getBoxPose({object?})` (a session read, `SESSION_READS`): `{object, figure, facing, roll,
steps, ownSteps, figureSteps, view, parts: [{segment, index, parent, name, node, turn, tilt, offset, swing, view, seen, base, end}]}`,
`roll` the pose's roll as stored (0 for none), a part's `offset` `[x, y]` as stored (`[0, 0]` for none), its `swing` the degrees
its stored angle is from its rest direction in the view on show (`boxes::rest_angles`, under the orientation its holder's part gives
it for an item that inherits one, the pose's scale and mirror), wrapped to (−180, 180] and 0 at rest in every view (rolled, mirrored
or held), which Properties shows as the part's Angle, its `base` `{x, y}` where
it starts on the stage in scene units (its segment's start, the row's `START`, `ObjectGeometry::starts`: its pivot drawn with its
offset and all above it) and its `end` `{x, y}` its handle (its joint, `ObjectGeometry::ends`), both `null` where the frame does
not place it, a part's `view` `{turn, tilt, steps,
turnDegrees, tiltDegrees}` its own turn and tilt in its parent's frame as the evaluation rounds them (`PartGeometry::view`; the
figure's own `view` is its facing), its `seen` `{turnDegrees, upright}` where it is seen from (`PartGeometry::orientation`: the
turn about the upright axis after every part above it, and whether that turn is all of it, no tilt or rest turning it too),
its `parent` the segment id of the part it hangs from (`null` at the root); `null` for a figure that is not a box figure. A figure's row (`styk_edit::figure_row`, `figureRow` in `src/lazy-table.mjs`, held to the same rows by
`tests/lazy-table.test.mjs`) has the kind `Box` for a box figure, `Item` for one whose `_styk.box.item` is true and
`Blocks` for a block layer's carrier, so the interface tells them apart without the definition.

**Every other command.** Copy, paste (within a document and from another), duplicate, delete, layers, stacking, scale,
opacity, joining, the figure file and the library, movieclips and range edits treat a box figure as any figure; the tween
gesture writes the held `_stykBox` with the angles it tweened. These refuse it, each with its message:

| Refused | Message |
| --- | --- |
| Changing its joints: every Build command that changes a definition's segments (`topology_edit_of`), Set Origin, Disconnect, a segment's shape (`convertSegment`) | `errors.boxFigures.aBoxFiguresJointsComeFromItsShape` |
| Copying a branch of it on its own | `errors.boxFigures.copyTheWholeBoxFigure` |
| Combining it with figures joined to it | `errors.boxFigures.boxFiguresCannotBeCombined` |
| A Pivot animation of a document holding one, a Pivot figure file of one | `errors.documentExportWorker.pivotCannotKeepBoxFigures` |

Build opens a box figure without changing it: its style edits run, and only what would change its joints is refused. A whole
definition replaced (`replaceFigureDefinition`, `replaceBoxModel`) is not a joint edit.

## Not built yet

Nothing of the engine's side. The interface ([BLOCKS.md](../BLOCKS.md#box-figures)) says what it does not do yet.

## Testing

`cargo test -p styk-edit --test suite -- box_pose::` (every command with undo and redo, a part dragged by its base following
the pointer under a roll, a mirror and a scale and its handle still swinging it, offsets set and put back part by part, flipped
and taken away by Reset pose, swings kept through a change of view on
a figure whose bones lie along its facing and of an item held through its holder's change of view, every whole-figure
rotation rolling it, mirrored, scaled, the flip sideways and upside down and with a roll, reset pose, a held item through
its holder's rotation and flip and a new shape, a new skin and shape, the read, the refusals, the figure file, the clipboard
between two documents, the tween gesture and the Pivot export; IK on a part switched on and off with nothing moving, its default
chain and the settings it refuses, pinned feet through a move, a roll, a turn, a tilt and a body swung, the hips moved down and
up with both feet staying on their pins and the stored offsets untouched, IK switched off and a pin released after a crouch
moving nothing (the slide kept as the offset), Reach set and refused, a pinned foot dragged (up too, under the pointer) and an
unpinned one swung as without IK; a hand read as static, not posed, its arm swinging it); `tests/box-figures.test.mjs` (the same on an editor the engine
owns, in verify mode, the picture handed over as bytes, a project saved and opened again, Build opened on one, IK on a leg and
the IK section it shows, Reach in it, a crouch with the foot on its pin, IK off after it); `cargo test -p
styk-eval --test suite -- boxes:: box_geometry:: box_joins:: box_ik::` (`tests/box_ik.rs` inverse kinematics: a foot pinned
where it is drawn at every view, mirrored and rolled, staying on its pin while the figure moves, rolls and leans, with an
offset, through a walk with planted feet tick by tick, across keys and views, a thigh and a shin and a tail of two parts, and a
figure holding an item; the hips lowered by half a leg and raised within and past Reach with both feet pinned (front, side,
three-quarters, mirrored, rolled, at the feet, at the hips, an animal, with an offset), the edge of Reach swept without a jump,
a foot dragged up onto its pin, a stored Reach of 0 to 1 and anything else read as the default, a crouch and a jump tweened
between keys with the feet on their pins at every tick, and a thigh and a shin sliding only what their bend cannot reach; `tests/boxes.rs` reading; `tests/box_geometry.rs` evaluation, a
part carrying what hangs from it, the swing a tween interpolates, a rolled figure the upright picture turned at several
facings and rolls (mirrored too), a rolled figure picked where it is drawn, a part's offset moving its picture by exactly that
much at every facing, rolled, mirrored and scaled, an offset tweened while a turn holds, bounds, picking and handles following
an offset, a roll tweened while the facing holds and the
record tween's roll, faces and their order within a part, a part's face order the same whatever swings, rolls, mirrors or
scales it and kept for at most `KEPT_ORDERS` views, a click taking the part drawn in front, shared corners, second layers,
ink, mirror, bounds and picking;
`tests/box_joins.rs` where a held figure starts, its order beside its holder, the orientation an item inherits, a sword in a
rolled figure's hand, a sword in a hand pulled away, a held item's swing tweened across its holder's change of view and roll, chains, stick figures and a
kept build across a view change; their documents made by the tests and `tests/support/boxes.rs`: nothing of any game); `cargo test
-p styk-raster --test box_order` (the order against a depth test through the CPU rasterizer: a coat around a box, a small box
before a long one whose centre is nearer, a long box across another at three quarters, as parts and as one part's cubes, every
view of 16; a head on a body keeping its order while an arm swings across it; three bars in a circle wrong at one corner only;
shapes and colours the tests make, the reference ray-cast by the test); `node --test
tests/game-art-item-shapes.test.mjs` (an item's model: grip, tip, slabs and what each face shows); `node --import
./tests/support/register-engine.mjs --test tests/box-joins.test.mjs` (Join on an owned editor, undo and redo); `cargo
test -p styk-eval --test suite -- build_memory::box_figures` (a steady frame built and encoded over the one before
last); `cargo test -p styk-export --test svg -- box` (a frame with faces is exported as one picture); `cargo test -p
styk-edit --test suite -- load:: load_robust::` (a box figure opens as stored; damaged copies are refused or noted,
never a panic); `cargo test -p styk-engine --test save -- box` (saved twice, the same bytes).
