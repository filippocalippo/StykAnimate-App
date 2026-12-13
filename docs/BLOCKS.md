# Blocks

Blocks lets a person animate block characters, mobs, items and tile worlds as flat pictures, in the look of
cut-out block animation: every part of a character is a box whose faces are pictures, shown in one of a fixed
number of turned views, and a world is a grid of flat tiles. This page is the contract for the whole feature.
It is built on the `minecraft` branch. The engine's side is detailed in
[engine/boxes.md](engine/boxes.md) (box parts) and [engine/blocks.md](engine/blocks.md) (block layers), the game
art in [GAME-ART.md](GAME-ART.md); each is written by the change that builds its subject.

Two words are kept apart everywhere, in stored names, modules and commands: a **box** is a part of a character
(`_styk.box`, `_stykBox`, `styk_eval::boxes`, `setBoxFacing`); **blocks** are the tiles of a world
(`blocks`, `_styk.blockPalette`, `_styk.blockWorlds`, the crate `styk-blocks`, `beginBlockPaint`).

## What must hold

- **Flat.** A part is drawn as its face pictures under a flat projection, sampled at the nearest texel, with no
  perspective, no shading by face and nothing drawn larger than the part: a skin's second layer is drawn at the
  size of the face under it. Nothing may read as bevelled or lit.
- **A turn holds.** Facing, a part's turn and its tilt are whole steps (eight views, or sixteen), stored with the
  pose, held until the next key and never interpolated. A swing is an ordinary joint angle and tweens as any
  other. Between two keys with different turns, what interpolates is the swing relative to the part's rest
  direction, so a part never sweeps through the difference of two views.
- **It is the app's own.** A box figure is a figure: it is selected, posed by its handles, joined, stacked,
  keyed, copied, saved to the library and given effects like any other. An item is a figure of its own, joined to
  a node with Join. A block layer is a layer, painted in Draw. There is no new workspace, nothing floats over the
  stage, and nothing is on screen for a person who does not use it.
- **A project opens anywhere.** The pictures a project uses are stored in it. Opening it needs no game art, and
  a build of the app that does not know Blocks keeps every field it does not understand.
- **Nothing of the game ships.** The repository and the app contain no texture, model or geometry file of the
  game. Tests use shapes and pictures made for the tests. Two player shapes (classic and slim arms) are the app's
  own data, because a skin is useless without them.
- **A delayed read belongs to its project.** A card, skin, palette, build or layer that finishes loading after a tab
  switch does not change the new project. A pack replacement or a toast's Undo also checks its original revision.
- **Heavy work has limits.** Every cache is bounded and named in [engine/memory.md](engine/memory.md); reading
  and unpacking run on workers; a gesture publishes the document once, when it ends.

## Box figures

A box figure is an ordinary figure whose segments carry a box. What it stores, how it is evaluated and drawn,
how figures joined to it are placed and ordered, its commands, its refusal by the Pivot export and its interface are built
([engine/boxes.md](engine/boxes.md), and below).

**Stored.** On the figure: `_styk.box = {version: 1, unit, steps, texture: {w, h}, inherit?, item?, source?}`
(`unit`: scene units per texel; `steps`: 8 or 16, the default for its poses; `inherit: true`: joined to a part of a box
figure it takes that part's orientation, as an item does; `item: true` marks an item; `source`: where its pictures came
from, below). On a segment: `_stykBox = {pivot: [x, y, z], end: [x, y, z], rest?: [rx, ry, rz], node?: true,
cubes: [{origin, size, uv, mirror?, rotation?, pivot?, layer?}]}` in texels, Y up, the front of the character toward +Z; `uv` is `[u, v]`
(the box layout) or one rectangle per face; `layer: 1` marks a skin's second layer; a `node` has no box and is a
place to join to (a hand). The segment's primitive stays the image segment and names the figure's texture, so a
build that does not know boxes still opens, saves and draws the document (wrongly, as one picture per part).
In a pose, on the object: `_stykBox = {facing, roll?, steps?, parts: {"<segment id>": {turn?, tilt?, offset?}}}`, angles
in degrees, keys ascending, an absent value 0. `roll` turns the whole figure in the picture plane about its origin,
clockwise as the viewer sees it (a figure facing right, rolled −90, lies on its back). `offset: [x, y]` moves a part as a
whole from where it hangs, in texels of the model in the figure's own frame (x to the viewer's right and y up as the figure
stands upright and unmirrored), at most 10,000 texels either way. Values are stored as given; facing, turns and tilts are
rounded to the step when evaluated, so changing the step count never invalidates a key, and the roll and offsets are not
rounded. A build that does not know the roll or an offset keeps it.

**Evaluated.** A part carries everything that hangs from it: its orientation is its parent's orientation, then its
own rest (stated relative to its parent, as the game's shapes state it), its turn and its tilt, and the figure's
facing turns the root. So turning or tilting a body turns or tilts its head and arms with it. A part's own turn and tilt
are made in its parent's frame, over its rest: a head turns about its body's upright axis, a leg that rests at an
angle sweeps around its body. The part is then swung in the picture plane by its joint angle relative to its
rest direction (the direction its bone is drawn in with no swing).
A part starts where its pivot falls under its parent's orientation, which is how a shoulder moves when the body
turns; the parts that hang from the root are placed by the model's origin, its centre of weight, at the figure's root.
A part's offset moves it from there as a whole, with everything that hangs from it (an arm pulled away from the
shoulder, a head lifted, a leg dropped, a body shifted over its legs): a move in the picture, scaled, mirrored and
rolled with the figure, never turned by a view, so its depth, its faces and its rest direction do not change and a part
moved but not swung is still at rest (where it now overlaps another part in the picture, the two are drawn in the order
their depths give, as for a swing). Offsets tween between keys as positions do.
The roll turns all of it, last, about that origin: every part, pivot, face, offset and handle, and each part's rest
direction with them, so a part at rest stays at rest and a figure lying down is its standing picture turned. Which faces
show, their order and their depths are not changed by it. Facing, turns and tilts hold between keys; the roll tweens as
any angle does (the shorter way round), so a fall or a spin is keyed like any other turn.
A part's handle is along its joint angle, at least four tenths of its bone's length from its start, so a bone seen
end-on can still be grabbed. Faces pointing away are left out; the rest are drawn back to front as a depth test would
show them, without one: of two boxes whose pictures overlap, the one nearer the viewer there is drawn later (exact for
boxes that do not pass through each other), the faces of a part ordered face by face and the parts of a figure part by
part, a part being one drawn item. Where boxes pass through each other (arms crossed through a robe) or a part would have
to be drawn between another's boxes, the order right over more of the overlap is taken; elsewhere the figure's own order
stands, and a stacking a pose sets for a part wins. A click takes the part drawn in front. Trigonometry that reaches a
stored value uses `styk-math`.

**Drawn.** Each visible face is one image record with `F_FACE`, whose face rectangle is a row of the list's
paints while the record keeps naming the whole picture, so the atlas, residency and the picture table do not
change. Both renderers clamp sampling inside the face rectangle, so faces need no gutter between them. Faces of
a part are written so that the corners they share are the same points in both records (styk-draw `F_FACE`):
they then meet without a gap or a seam and nothing is drawn twice, so no edge is ever extended under a neighbour.
A face whose picture has no ink is not drawn once the texture has been decoded. An SVG export of a frame holding faces
is one picture of the frame.

**Joined.** A figure is joined to a box figure with the ordinary Join, to any part's handle; a node part (a hand) is a
handle that exists for this. A hand is a place to hold, not a joint to pose: it reads as static, so while posing it shows
no handle and a press at the end of the arm swings the arm; the Join tool and a Library drop still offer it. It starts at that handle as the pose evaluates it, in every view. It is drawn just in front
of its holder when the end of the part it is joined to is nearer the viewer than the holder's upright axis, and just
behind it when farther (level with it, a held box figure goes the way it points); this is worked out for each frame and
never stored, and only while both have the same stacking order, so a person who gives the held figure another Order
places it for good. A box figure that asks for it (`inherit`; an item does) takes the orientation of the part it is
joined to, its rest, turn and tilt and all above it and its holder's roll, and turns by its own facing within it, so a
sword turns with the arm and stays in the hand of a figure that rolls. Between keys its swing tweens from what its hand
gave it at each key, so it never sweeps when its holder turned or rolled between them. A held stick figure follows the
same order; a stick figure holds anything as it always did.

### A model made for posing

A box model is a posing rig, not the game's skeleton. Whatever a reader starts from, the model it hands over obeys
these rules (the game-art reader's rig pass, `src/game-art/shapes-rig.mjs`; [GAME-ART.md](GAME-ART.md), Shapes). The
pictures at rest do not depend on them: a rig decides where parts hang and turn, never where a cube rests.

1. **The origin is the centre of weight.** The model's origin `(0, 0, 0)` is where the figure is held, moved, rolled,
   scaled and turned about, and it is where the trunk turns: the hips of an upright character, the middle of the body of
   a long animal. The ground is wherever the lowest point at rest is (below the origin). This replaces "the feet stand
   on Y = 0". The figure stays centred on X = 0.
2. **One trunk.** Exactly one part with cubes hangs from the root with its pivot at the origin: the trunk (the body).
   It comes first and is the root part that carries the others. No other part has its pivot at the origin.
   - **Upright** (the trunk is at least as tall as it is long front to back and legs stand below its lower end: parts
     that carry the figure, not tentacles or a tail that hang): the trunk's pivot is the middle of its lower face (of the
     lowest of its boxes the legs stand below: a villager's body under its robe, an iron golem's waist under its chest)
     and its end the middle of its upper face. The parts that stand below it (legs) hang from the root, so the figure
     bends at the waist. Everything else hangs from the trunk or from a part that hangs from it. A trunk that would
     carry nothing, or a leg whose joint would fall on the hips (a bat's feet), makes the figure long instead.
   - **Long, or nothing standing below** (a pig, a fish, a slime, a ghast): the trunk's pivot is the middle of its box
     (all its boxes together) and its end the middle of the face its head is on: its front or back when it is clearly
     longer front to back than it is tall (a quarter longer) and than it is wide, else the face toward its head (the
     upper face without a head). Every other part, legs included, hangs from the trunk or from a part that hangs from
     it: swinging the trunk turns the whole animal about its origin.
3. **No invisible parts.** A part without cubes that is not a node (a hand) does not exist: what hung from it hangs
   from the closest part above it, its rest carried into them.
4. **A part hangs from what it is attached to.** The game's own parent is kept when it has cubes; a loose part (the
   game keeps many beside the body) hangs, nearest the trunk first, from the part its pivot lies in when that pivot is
   near the part itself (a horn on a head), else from a part it touches (a worm's segment on the next one in), else
   from the trunk. A loose leg that touches the trunk hangs from the trunk.
5. **A joint is where the part meets its parent:** at its face nearest the parent's boxes (the deepest inside them
   when several reach in). A pivot the game put somewhere else (a body turning about a point on the ground, a head
   turning about the middle of the body) is moved to the middle of that face; the game's pivot, brought onto the part's
   box, stays when it lies within a quarter of the part's length of that face (a shoulder near the top of an arm). The
   end is the middle of the far face along the part's long direction from the pivot (any face when the box's sides tie
   or the pivot is half way along it), on a box of the part, at least one texel from the pivot and never on another
   part's end.
6. **A handle only where something is posed.** Decoration that never moves by itself (a nose, a beak, a comb, horns,
   eyes, a hat's brim) belongs to the part it sits on: its cubes become that part's cubes (a cube's own rotation
   carries a rest the decoration had). So does a part wholly inside the part it hangs from. What a person poses stays a
   part: head, jaw, ears, each limb and its segments, wings, tail and its segments, fins, tentacles.
7. **`facing`** (optional, degrees, a view of the model's steps, absent 0) is the view a figure made from the model is
   first seen in: 90 for a long animal (seen from its side, facing right, where its bones lie in the picture: its
   trunk's end on its front or back, or, without a head, its boxes together half as long again front to back as they
   are tall), absent for an upright one.
8. **Frames.** A part that carries other parts is stored in the figure's frame, its own rest folded into its boxes, so
   what hangs from it turns and tilts about the figure's axes (a laid-down body's head turns about the upright, not
   about the body's length); any other part keeps its rest (a raised arm still holds its item along it).

**Edited.** `insertBoxFigure` makes one from a box model and its picture (the picture handed over as bytes) on the
active figure layer, as a library figure is inserted. `setBoxFacing`, `setBoxPart`, `stepBoxTurn`, `setBoxSteps` are
session commands, one history step each, part of an open gesture when there is one; a change of view keeps every
part's swing, and the swing of an item the figure holds, and a swing is today's pose edit. `setBoxPart` also sets a
part's offset; `moveBoxPart` moves a part by a pointer's move in scene units, through the figure's roll, mirror and scale,
so a part dragged by its base follows the pointer exactly (a drag is one undo); `resetBoxPart` puts back a part's offset,
its turn and tilt, its swing, or all of them, of one part or every part, in one step. A part's handle is still dragged to
swing it, about its base wherever it was moved to. Rotating a whole box
figure (Rotate figure, the inspector's Angle, the canvas transform, a range of frames) turns its roll and every stored
angle together, so it turns as one piece; scaling scales it about its origin; Reset pose stands it up at rest in its
views, on one frame or across a range. A flip turns a box figure to face the other way, its skin unmirrored and its roll
mirrored (lying on its back, flipped, it still lies on its back), each part taking its mirror image's pose and offset mirrored
and what a hand holds going to the other hand with it, so a raised sword is still raised; flipped upside down it is that
turned a half turn more. Reset pose also takes the offsets away. A held item keeps its swing
under what its hand gives it through all of these. `replaceBoxPicture` gives every instance a new skin and
`replaceBoxModel` a new shape (classic to slim arms), keeping poses part by part. Inverse kinematics works on a box figure as on a stick figure: IK on a foot or a hand pins it where it is
drawn, and while pinned the leg swings about its hip and slides along itself so that the foot stays exactly on its pin while
the figure moves, rolls, leans or turns: up into the body as the hips go down (a crouch), back out as they rise, within its
Reach (a share of the leg, a quarter by default), and a pinned foot dragged anywhere, up included, takes the leg with it. The
slide is solved on every frame and kept as the part's offset only when the pin is let go of. A leg or an arm drives itself
alone by default, and stretch and a bend side for a single part are not offered; Reach is offered in Stretch's place
([engine/boxes.md](engine/boxes.md#inverse-kinematics)). `getBoxPose` is what the interface
reads of a pose, its roll, each part's offset and where each part's base and handle are on the stage included. Every other
command works on a box figure as on any figure, except those that would change its joints (Build, Set Origin,
Disconnect, copying a branch of it) and Combine, which refuse it with a message.

**Refused.** A Pivot file cannot hold a box figure: the export names the feature, as it does for the others it
cannot keep (a Pivot figure file refuses only when the figure it saves is one).

**In the interface** (`src/blocks/`: `characters.mjs` wires it, `box-turn.mjs`, `box-grab.mjs`, `box-dial.mjs`, `box-sections.mjs`,
`box-pictures.mjs`, `skin-dialog.mjs`; styles `src/styles/features/blocks-characters.css`).

- *Adding one.* The Library's Characters, Mobs, Items and Interface cards put their figure at the stage's centre (a
  double-click or Enter) or where the card is dropped, one history step, with the turn step the editor setting
  `blocksTurnSteps` gives. **Your skin…** (and the Add menu's **Character from skin…**) opens a small dialog: choose a skin
  file or drop one, or pick one of the game's own skins in the row of their faces under the preview (until then it shows
  what a new character wears: the game's **Steve** when the game is connected, which the row shows chosen, else the app's own
  plain skin, with one line, "Connect the game to use its own skins.", and the Library's **Connect game art…**; skins
  connected while the dialog is open are offered at once), the arms preselected from the file or the game's skin (the
  game's slim skin with Slim), a preview the engine draws that turns with the same dial Properties has, and **Add
  character**; the figure is named after the file or the game's skin. A game skin is stored in the document as any chosen
  skin is ([GAME-ART.md](GAME-ART.md#the-games-own-skins)). **Player name…** (where the build can look one up) asks for the name and says that the typed name is sent
  to the game's service: **Look up** shows the player, and **Add character** (or Enter) with a name not looked up yet looks
  it up and adds the player once found, named as the profile writes the name in whatever case it was typed; a failure (no
  such player, no connection, a rate limit, a service that changed) says what happened in the dialog, which stays open with
  the name typed ([GAME-ART.md](GAME-ART.md#a-skin-by-player-name)). A PNG of a skin's size dropped on the stage opens the same dialog, with **Add as picture** for an
  ordinary image; any other picture is imported as before. The Add menu's **Blocks…** opens the Library on Blocks with its
  search focused.
- *Selecting a part.* A click on a part's faces selects that part (the artwork pick answers the part under the point,
  `picking::box_part_at`), as a click on a limb's stroke selects that joint: the nearest of the parts there. A press keeps
  the selected part while it is under the pointer, though another is in front of it, so a drag swings what was chosen; a
  click again on it where parts overlap selects the one behind (the pick lists them, `box_parts_at`), round to the nearest
  after the last, and the message slot says so ("Right arm · click again for the part behind").
- *Turning on the stage* (`box-turn.mjs`; the arithmetic in `box-grab.mjs`). Holding the depth key (D), a person takes a part
  where they like and pulls: the point of the part under the pointer follows the pointer, the part turning and tilting
  together in whole views in one drag. The point held is the one of the part's own boxes under the press (on its faces toward
  the viewer, the nearest), in the part's frame; where it lands in another view comes from the pose's `orient` and `linear`
  without asking the engine ([engine/boxes.md](engine/boxes.md), "What the interface reads"). Each way the part can turn (its
  turn and its tilt; for the whole figure its facing and its body's lean) moves that point some way on the screen at the
  press, and a drag along that way turns the part that way, the views following as the point would follow the pointer; the
  two ways add up. Seen from the front, a drag sideways across a head turns it and a drag up tilts it; a diagonal drag does
  both; seen from the side, a drag up at the face raises the face and the same drag at the back of the head lowers it, and a
  drag forward over the top nods it; a limb hanging down twists when its surface is dragged sideways and comes forward when its
  end is pulled forward. Two ways that move the point alike (within a cosine of 0.8) leave the drag to the one that moves it
  further, so the head over the top nods rather than turns. A short lever turns more slowly (a press on the axis of a turn
  turns nothing that way, and no part turns faster than a radian every 16 px), and a view that would turn the held point
  away from the viewer is never walked into, so a part turns as far as the point can follow (a head grabbed at its face turns
  to its side, no further). A view changes a fifth of a view past half way, either way, so a pointer resting between two never
  flickers, at most four views a pointer move; the views come from where the pointer is, so bringing it back brings them back.
  A flick under 180 ms turns at most one view either way, a short one the view it went toward. The part is the one whose faces
  are under the pointer (the artwork pick; the selected part where parts overlap), whatever the tool and whether joints are
  shown, on a figure selected or not. Over the body (the figure's trunk: the part at the root that carries others, or its one
  root part when that carries nothing, `trunkOf`) the drag turns the whole figure (its facing) and leans the body; over the
  figure's origin, or over no figure while one box figure is selected, it acts on the selection as Q and E do (a whole
  figure's tilt is its body's lean), held by a point in front of the middle of its boxes (half their diagonal before it, as if
  it were a ball that size). Over a joint of a figure with 3D parts, or the artwork of a figure that is not a box figure, D
  keeps posing 3D parts in depth; a flat figure's joints are passed over. A drag is one history step; Esc puts it back. Nothing
  is drawn on the stage for turning: the message slot names what a drag would turn and its view ("Head · front · 0° · drag to
  turn it"; over the body the figure, "Steve · front · 0° · drag to turn it"), and while a turn is under way what turns and its
  view, with its tilt when it has one ("Head · turned right · 45° · tilted up · 45°").
- *The view a part is seen in.* Everything that names or sets a part's turn (the dial, the words beside it, the message
  slot) uses the view the part is seen in on the screen, not the turn it stores relative to the part it hangs from
  (`seenView`, src/blocks/box-turn.mjs): the figure's facing plus the turns of every part from the root down to it, in
  whole views of the pose. A head left at rest on a character facing right reads "Facing right"; choosing the front on
  its dial stores the turn that shows its front (the chosen view less what its parent shows, `turnFor`), one history
  step. Down a chain with no rest or tilt in it this is exactly where the engine sees the part from (`getBoxPose`'s
  `seen`); below a part that leans it is still the facing plus the turns, which is where the part faces. A step (Q, E,
  the turn buttons, a D-drag) turns a view either way from there. A figure drawn mirrored (its mirror flag) reads every
  view the other way round, as its picture shows it, and steps follow the screen; a flipped one needs nothing, its facing
  and turns being negated. A roll turns the picture, not the view: lying down, a head is still seen from its right. The
  whole figure (its Facing, its body) shows and sets its facing. A part's **Tilt** is its own, in its parent's frame:
  tilts about axes a turn lies between do not add up, so a number summed down the chain would be wrong as soon as the
  head turns on a leaning body. While a part above it is tilted, Pose says whose tilt it rides on ("Head's tilt adds to
  Body's (tilted up · 45°)").
- *Finding out.* The first three times a person clicks or adds a block character (once a session; the editor setting
  `blocksPosingHints` counts them), the message slot's quiet hint says how it turns: "Q and E turn what you selected, Shift
  tilts it, or hold D and drag on the character". The shortcut editor lists Turning, and the dial's tooltip and steps name
  their keys.
- *Keys.* Q and E turn the selection a view (Shift: tilt; for the whole figure Shift leans its body, and a figure without
  a body says it has none to tilt), Animate's own keys; a held key repeats a view about every 150 ms and the hold is one
  history step. Because Animate's keys are on wherever a person animates, giving Q or E to another command in the
  shortcut editor is a clash there as within one context (`findHotkeyConflicts`), and the person's own binding wins. Flip (Shift+H, Shift+V, the quick row, the menu) with a part of a box figure
  selected flips the whole character, the part staying selected: a part's own angle flipped alone is not what a person
  flipping a character means.
- *Moving a part* (src/blocks/part-handles.mjs, the one module that knows the engine's part offsets). The selected part
  shows a second handle where it hangs (an arm's shoulder, a leg's hip, the head's neck), in the orange of a figure's
  origin beside the red end that swings it; only the selected part shows it, drawn over the others, so a small character
  stays calm. Every handle of a box figure (a part's end, this base, the origin) is the size the app's joints have at their
  fullest at that zoom (`baseHandleRadius`, src/canvas-interactions.mjs): a hand (a part of no length) or a bone seen end-on
  does not shrink the joints around it, as a short segment of a stick figure does. The trunk (the part that hangs from the root with its pivot at the model's origin: the body) has none, and
  no Position or Put back in place: moving it is moving the figure, which its origin does. This is read from the model,
  not a name: legs that hang from the root beside the trunk keep theirs. A base that would touch another handle of its
  figure (the head's on the body's end) is drawn and found one handle-width along the part's own bone instead (never
  past half the way to the part's end handle), so each of them is grabbed where it is drawn; it is placed again when a
  zoom resizes the handles, and stays where the press found it, under the pointer, until the release. Dragging it moves
  the part and everything that hangs from it under the pointer (`moveBoxPart`, one history step, Esc puts it back), each
  move costing what a joint's drag costs: the edit and a redraw, Properties following on the release. Before the press
  the cursor and the message slot say what it does ("Head · drag to move it as a whole · double-click puts it back"),
  and the message stays through the drag (with the depth key held they give way to turning); a click without a move
  changes nothing. A double-click on it, **Put back in place** in the stage menu and **Put back** in Properties put it
  back where it hangs, and **Reset part** (the menu, the quick row, Pose's title, a shortcut a person can give it) puts
  all of its pose back at rest, the trunk's too. An engine without part offsets shows none of these.
- *Properties.* A box figure leads with **Facing**, a selected part (its body too) with **Pose**: a dial (one canvas painted in place, a
  `role=slider` and one tab stop whose value a screen reader says, "Turned right, 45°") with a notch per view, seen from
  above with the viewer at the bottom, and the figure or the part as it is seen in the figure now (its facing, every turn
  above it and the roll) drawn in its middle by the engine's preview worker, so its mark and its picture show the same view; a press on a notch or a drag around it turns it (a drag is one history step), the arrow keys step it,
  Home goes to the front; beside it the view's words and a step either way; **Tilt** for a part in the Order stepper's
  grammar ("Tilt ↓ 0 ↑", its label dragged sideways a view every 24 px) beside its **Angle**: its swing in the picture, 0 at
  rest in every view (a head facing right, a mirrored or a lying figure's included), typed or dragged by its label (one
  history step), and
  under Facing the same Tilt of the body (its lean);
  its **Position** (not the trunk's), X and Y in scene pixels at the figure's scale from where it hangs, typed or dragged
  by the label, with **Put back**; the views a turn has (45° │ 22.5°). A part has no Joint section, and its Style holds only its opacity (a
  box part is drawn by its depth and shaped by its model). Its quick row is Flip (the character) and Reset; a box
  figure's says On top and Behind for its draw order, never Front and Back beside a Facing dial. Transform's **Angle** of a box figure is its roll (`figureAngleDegrees`,
  src/blocks/box-turn.mjs: 90 lies it down clockwise), written through Rotate figure, so the body's own swing does not show in it. A mob's **Looks** are the choices the service lists for it (switches,
  selects and colour swatches, only those it has and those whose `requires` hold), each change one history step that gives
  it the new shape and picture (`replaceBoxModel`), its pose kept; a player's **Skin** shows its picture, **Replace…** and
  Classic │ Slim; a figure whose pictures came from a pack that is not the one in use says where they came from, with **Use
  current pack**. Nothing in them shows key state.
- *Touch.* The modifier dock offers **Turn** (the held D) while the selected figure is a box figure.
- *Build* opens a box figure unchanged and says, while it is open, that its joints come from its shape.

In the timeline a turn is part of the pose key, as `_stykBox` is: it holds until the next key in both views, the Simple
view's cards and inbetweens are drawn from the document as the stage draws it, Auto key keys it as any pose edit, and the
tweener tweens the swing and keeps the earlier key's view.

## Items

An item is a box figure with one thin part, one texel deep, made from the item's picture
([engine/boxes.md](engine/boxes.md#items)): its front is the picture and its back the picture's mirror, its edges the
texels at each edge, so turned edge-on it is a thin line in its own colours; its origin is at the grip (a tool's handle,
a block's middle) and a node marks its tip. It inherits the orientation of the part it is joined to. A held block is the
same thing with a block's picture. Join works for it as for any figure.

Dropped from the Library onto a joint of any figure it is inserted and joined there in one history step, with no facing
of its own and at rest in the hand (a hand holds it as a tool, the holder lying down too); while it is dragged over a joint the cursor carries its picture and the message
slot says where it would be held ("Drop to hold in Steve · Right hand"), and afterwards what was held where, with Undo.
Dropped elsewhere it is only inserted ([FIGURE-JOINING.md](FIGURE-JOINING.md#joining-to-a-box-figure)). An interface
picture (a heart, the hotbar, its selection) is a flat figure of its own made by the service (`sprite`), inserted the same
way.

**Not built yet.** A figure of interface pictures with a choice per state (hearts full, half or empty; a hotbar slot
selected): each sprite is a figure of its own today, and a figure that switches between them needs the pose choices of
`src/rig-pose-choices.mjs` to take the pictures of a box figure's part.

## Block layers

A block layer holds a grid of cells, each empty or one block. It can be far larger than the stage. What a document
stores, its limits, the structure commands, the editing of its cells, drawing, the reads below and the interface that
paints it in Draw are built.

**Stored.** The layer: `_styk.layers.byId[id].blocks = {version: 1, cell, origin: {x, y}, shade: {darken, tint}}`
(never together with `drawing`; `tint` `#rrggbb` or `null`). The document's palette: `_styk.blockPalette = [{id,
name, data_url, frames, frametime, order?, tint?, mean, source?}]`, `data_url` a PNG whose `frames` frames are
stacked downwards, `frametime` in game ticks (20 a second), `mean` `[r, g, b, a]`; a cell holds a palette index
plus one, 0 for empty, so a block keeps its place for good; `id` is the block's stable name, so changing pack
replaces pictures and never cells. A world state: `_styk.blockWorlds[worldId] = {version: 1, layer, at: [cx, cy, …],
cells: [[4096 numbers], …]}`, chunks of 64 by 64 cells, a lazy table the interface never fetches. A key on the
layer's row holds a carrier figure (one transparent picture, `_styk.blocks = {version: 1, world}`) that names its
world, as a drawing layer's key holds its cel; each key has a world of its own, and a copied key's world shares every
chunk with the world it copies until an edit. Chunks are shared between keys, history and copies by the
store's copy-on-write, and written to a file once.

**Limits.** 4,095 palette entries; chunk coordinates within ±1,024; 1,024 chunks a world; 4,096 distinct chunks
a document; `cell` a whole number of scene units from 4 to 128; the origin whole scene units within ±8,388,608, so
every cell corner is exact in single precision. Opening refuses what breaks one, with a message saying which.

**Drawn.** In the stage, playback, onion skins, thumbnails, the camera monitor and every export, a key's world is drawn in
its carrier's place among the layers, in painter order on the processor and on every graphics adapter (a block layer above
a figure hides it where a block is, and a translucent block shows it): one `K_BLOCKS` record for each chunk that is not empty, naming the world's corner and
edges and its place in chunks, so chunks meet exactly under any transform (a movieclip around the layer turns and scales
it, the layer's parallax and the camera move it). The GPU keeps the chunks' cells in an integer texture
across frames, within a budget of as many chunks as a document may hold, and looks each pixel's cell up, then the
block's picture in the sprite atlas, at the nearest texel: exact at any zoom, without seams inside a chunk or between
chunks. A cell smaller than two device pixels is drawn in its block's mean colour, and so is a block whose picture is
not loaded yet. Animated blocks advance with the scene's time, by the palette's rows alone. The layer's darken and
tint multiply the result. The CPU rasterizer does the same arithmetic. A frame names the pictures its blocks show, so a
document whose pictures load on demand keeps their pages. A world is drawn from the document's own chunks, never a copy,
each chunk once a frame however many keys and onion skins show it, so a chunk that did not change is never uploaded again
([engine/blocks.md](engine/blocks.md#drawn), [engine/rendering.md](engine/rendering.md#blocks)). A click on artwork never
picks a block layer's carrier; measured for alignment or a camera fitted to a selection, it is its world's filled cells. An
SVG of a frame with blocks is one picture of the frame; a Pivot file cannot keep block layers, and the export says so.

**Edited.** Built: `createBlockLayer` (with its first key showing an empty world), `setBlockLayer`,
`addBlockDefinitions` and `replaceBlockPictures` (by id), a blank or copied key through the timeline's own key
commands, and `deleteLayer` taking the layer's worlds, each one history step; a block layer refuses figures, keys
that do not hold, and filters on its carriers (legacy Break and animated Place clips are effects of the layer, [below](#breaking-placing-and-drops)). Also built, each one history step with undo and redo
([engine/blocks.md](engine/blocks.md#editing)): a paint gesture for Place, Break and Box (`beginBlockPaint`,
`updateBlockPaint`, `commitBlockPaint`, `cancelBlockPaint`) and a move gesture for a selected rectangle that moves, copies
and flips it (`beginBlockMove` and the rest) keep a draft in the session that the stage draws in place of the stored world,
and nothing is stored, published or patched until they end; `fillBlocks` (the joined cells of one value, or air only, up to
65,536 cells), `clearBlocks` (a rectangle or the whole key), `replaceBlocks` (one block by another in a key or the whole layer)
and `importBlockWorld` for a world built on a worker, which crosses as bytes with its own palette. A block the palette lacks is
added by the edit that places it, in the same step. With Auto key on, an edit away from a key makes a key at the
playhead whose world starts as a share of the one on show; off, it edits the state on show for its whole hold. Either way
an edit carries forward into later keys wherever they still held the cell's old value; a blank key is an empty world.
`blockAt` answers the cell, block and square under a point, and `blockChanges` the cells that appear or vanish at a key
([engine/blocks.md](engine/blocks.md#queries)).

**In the interface.** Built (`src/blocks/block-*.mjs`, their styles in `src/styles/features/blocks.css`; Draw asks them
wherever the layer kind decides, [DRAWING.md](DRAWING.md#a-block-layer); the build reader and the picture maker they share with
the game-art service and the build worker load lazily through `block-readers.mjs`, so the app's launch files stay as they were):

- **Making one.** *New block layer* is offered wherever a drawing layer is made: the second row of Draw's + corner list, the
  timeline's New layer split and its menu's New layer rows, and the Layers popover's foot. The layer ("Blocks 1") is made,
  selected (in the editor, the app and the timeline) and Draw opens on it, in one history step that also holds its first key
  for the whole animation (the timeline's own insert of frames on that layer alone), so a world painted once shows on every
  frame, where a drawing layer's first cel holds one frame; when the palette lacks the current block, the block joins it in the
  same step, so the first stroke is drawn as it goes. A layer's row in both timeline views
  reads as a drawing layer's does: a key wherever the world changes, hollow keys over neutral cels, and a block glyph after
  its name.
- **The tools.** While a block layer is selected in Draw the rail shows **Place** (B), **Break** (E), **Fill** (G), **Box** (U),
  **Select** (L), **Pick** (I) and **Pan** (H, and Space held), within the rail's eight; selecting a drawing layer gives the
  painting tools back. Place paints the current block along the pointer, a right-drag breaks, Shift continues from where the
  last stroke ended in a straight line and Alt picks; Box drags a rectangle (a right-drag is air); Fill fills the joined cells
  of the block under the pointer (**Replace same**) or the joined empty cells (**Fill air**), up to 65,536 cells; Select drags
  out a rectangle of cells, a drag inside it moves its blocks (**Copy** in the options, or Alt, leaves them where they were),
  and **Flip horizontally**, **Flip vertically** and **Delete** act on it; Pick makes the block under the pointer the current
  one. Each gesture is the session's paint or move gesture: a pointer's points are gathered and sent once a frame as one paint
  step, drawn from the draft, and nothing is published until it lands as one history step. A quiet outline (the brush ring's
  two lines) marks the cell under the pointer, the marquee's line a box in progress and Draw's pixel selection line a
  selection. Points are the stage's scene points: the editing stage is not seen through the camera, so a layer's parallax
  does not move it there.
- **The stage header** shows, for Place, Box, Pick and Fill, the current block (its picture and name; a click goes to the
  palette's search) and the **hotbar**: nine slots, chosen with the number keys 1 to 9 or a click; a block dragged from the
  palette lands in a slot, and a slot's menu clears it. Choosing a block selects the slot that holds it, else puts it in the
  first empty slot, else (all nine full) in the active slot, as the game's inventory does. Fill adds its mode; Select its commands while a selection exists. Slots and the
  blocks used last are kept by block id between sessions (`blocksHotbar`, `blocksRecent` in the editor settings).
- **A world wider than the stage.** Pan and zoom go anywhere on the layer (zoom down to 0.1%); the artboard stays drawn as
  the camera's frame. Fit (Shift+1) frames the artboard; Fit selection (Shift+2, and the zoom menu's row) frames the
  selection, or the blocks of the key on show. The canvas Grid, while a block layer is selected, draws the layer's cells
  over the whole stage, coarsened below eight pixels as it always is.
- **The palette** is the one **Blocks** section of Properties with Place, Fill or Box: a search field and a category
  (Recent, All, then the catalogue's categories) on one row, then one grid of every block. The grid is one focusable
  listbox whose active option is one fixed element, named after the block it stands for with its place in the list; it is
  drawn on a canvas from the packs' atlases at a whole number of device pixels a texel, never smoothed, only its visible
  rows, 36-pixel tiles (44 under touch). Typing, scrolling and changing category redraw the canvas and insert nothing; one
  fixed hover element follows the pointer, so the app's tooltip names the block under it and a drag from it reaches a
  hotbar slot. Arrow keys, Home, End and Page keys move, Enter chooses, Shift+F10 or a right-click opens the tile's menu
  (Paint with this block, Put in slot). Search keeps the blocks that hold every word typed, by name, category or id, the
  Library's own rule. A block chosen joins the document's palette then, as one history step, under its catalogue key
  (the id a build brought in gives it), its palette entry made by the build reader's own function
  (`src/blocks/structure-pictures.mjs`). With no game art connected the palette offers eighteen plain blocks the app makes
  itself (flat colours with a simple generated texture) and one quiet line with **Connect game art…**.
- **The layer's own settings**, in Properties with Break, Select, Pick or Pan: **Block layer** (Cell, Darken, Tint; its
  title action clears the shade), the layer's **Parallax** (the layer's own control), and **Pictures**: how many blocks the
  project holds and where their pictures came from ("18 blocks · 1.21.5", "made by the app", "3 without a picture"), with
  **Use current pack**, which gives every block of the project the connected game art's look for its id (and its
  variant): its picture, frames, frame time and order, tint and mean colour, as one history step (`replaceBlockPictures`). A scrub of a field lands as one `setBlockLayer` when it ends.
- **Time.** With Auto key on, an edit away from a key makes a key at the playhead; off, it edits the world on show for its
  whole hold, with the drawing layer's wording under the inspector ("Blocks · frames 1–20 · editing hold"). Blank keys,
  copies and holds are the timeline's own commands.
- **The Library's block cards** do what the palette does: a double-click or Enter chooses the block for painting, selecting
  a block layer (or making one) and opening Draw when needed; their menu has *Paint with this block*.
- **Touch.** One finger places and drags a line, two fingers pan and zoom; the modifier dock offers Line and **Pick** with
  Place, Pick with Fill and Box, Copy with Select ([TOUCH.md](TOUCH.md)).
- **A carrier is never a figure.** A click, a box selection in either mode, Select all and a block layer's timeline row
  never select a carrier (`editor.isBlockCarrier`, the editor's selection leaves them out), no handle is drawn for one,
  the figure library never lists one (its figure row's kind is `Blocks`, `styk_edit::figure_row`), and the status bar's figure count
  leaves it out, during a gesture too, when the frame on show is the one the session composed of every layer (`frameRow`'s
  `carrier`); a stored keyframe never holds one. A layer's members (`figureUids`) still name its carriers: the engine places
  and draws a key's world through them, and nothing shows that list.

## Bringing in a build

A build saved from the game or its tools (a `.schem` schematic of versions 1 to 3, a structure `.nbt`, a `.litematic`)
is read on a worker into a flat world ([BUILDS.md](BUILDS.md)): seen from the front, back, left or right, either one
layer of its depth or the nearest block along it, with an optional second world for a wall layer behind (the first
solid block behind whatever is empty or see-through). Each block state becomes the block of its catalogue key, with a
variant where a flat side view shows something else (a log's end or its side turned, a slab's half, a stair's steps);
a block without a picture is a stand-in coloured by its name, under the id it would have, so the shape is always there
and its picture can come later. `readBuild(file, options)` (`src/blocks/builds.mjs`) answers the packed world, its blocks,
the counts, the blocks without a picture and a small preview, and `importBlockWorld` brings it in as one history step. The
old numeric `.schematic` is refused with a message that says so.

**The dialog** (`src/blocks/build-dialog.mjs`). A build file dropped on the stage or chosen through File › Import opens a
small dialog: the reader's preview of the slice and the build's size, **View** (Front, Back, Left, Right), **Slice** (What
shows, or One layer with its depth), **Into** (a new block layer named after the file, or the selected block layer), for a new
layer a tick that adds the wall behind as a second, darker layer under it, and how many blocks have no picture yet. Each
change reads the preview again; **Bring in** reads the slice and lands it, the new layers and their blocks, as one history
step (the session's batch; a new layer's key held for the whole animation, as above), standing on the artboard: its middle at the artboard's middle, its lowest row near its bottom.
Draw opens on the layer, and the message says what came in, with Undo.

## Breaking, placing and drops

**Paint or animate.** Place and Break edit a sparse painted world. To animate just one tile, click it with Select in Draw
(or choose **Select to animate** beside Break) and choose **Convert to block entity**. A drag still selects a rectangle.
In Animate you can also right-click an uncovered painted tile and convert it directly from the canvas menu.
The selected figure opens in Animate on its own track immediately above its world. Earlier frames keep their tiles.
From the playhead, the tile is lifted out of every matching held exposure up to the first authored change at that cell.
A later replacement or reappearance still belongs to the world. One undo restores the entire conversion.

**Properties.** Scrub **Breakage** from 0 to 100 or use **Animate break**. It keys the current progress and a fully
broken pose the requested number of frames later. The keys are ordinary timeline poses: move the second to retime,
change the first key's easing, or add partial cracks by hand. The shortcut refuses to replace later work or to retime
other figures on a shared track. At 100% the figure becomes a small drop, or disappears with Show drop off; select its
timeline row to restore it. Size, lift and Float control the drop. The drop is the same figure: translation and
opacity still work and the pose keeps playing after saving or opening on a computer without the original pack.

**Compatibility.** Animated Place and existing Break clips remain effects of a block layer: clips whose target is the layer, lying under its
row, edited in the Effects panel, saved, undone, copied and pasted like any clip. The effect only draws; the blocks
change at a key of the layer, which the tool that makes the clip writes in the same history step.

**Stored.** An ordinary clip of `_styk.vfxClips` (start, duration, offset, switch, strength, fades, keys) whose `target`
is `{kind: 'layer', id}`, the id of a block layer, and whose one effect is `blockBreak` or `blockPlace`. Their
parameters: `x` and `y`, the top-left cell in the layer's own cell coordinates, and `width` and `height` (1 to 8), so a
clip names at most 64 cells; Break's `pieces` (how many of the block's sixteen pieces fly, 0 to 16, 16 by default), `drop`
(on by default) and `collector` (the unique id of the figure that collects the drop, 0 for none); Place's `puff` (off by
default). `effectStrength` is the opacity, as for every generated effect. A layer target holds only these two effects,
and they go on no other target. The clip stores no picture: the blocks are read from the layer's world. The cracks are one
palette entry, `effect/cracks`: ten square frames stacked downwards, the game's own crack pictures composed by the
interface when game art is connected, else a pattern the app draws; the first Break clip adds it, no cell ever holds
it, and the layer's Pictures do not count it. A build that does not know these effects reads the clip as a record it
cannot read and keeps it; a document without them is drawn, saved and exported as before.

**Evaluated** (`styk_eval::vfx::blocks`), from the world each key of the layer holds (held until the next key), for each
named cell: Break takes the block the cell holds on the clip's first frame, and its *moment* is the first frame inside
the clip where the cell holds something else; Place takes the block the cell holds on the clip's last frame, and its
moment is the first frame inside the clip where the cell holds it (none when it held it already before the clip). A
cell whose block does not change inside the clip draws nothing, so a moved, trimmed or pasted clip never draws over a
block that stays. Everything the effect draws lies inside its clip.

- *Break.* From the clip's start to the moment, cracks over the cell in ten even stages. At the moment the block's own
  picture flies apart in square pieces of a quarter of its side (sixteen a block, `pieces` of them chosen by a hash): each
  is drawn a little smaller than its quarter, at a size of its own and a little off its place, and is already a frame into
  its flight on the moment, so the block never seems to stay a frame longer and the burst never reads as a grid; it darts
  outwards from where it was in the block and up, slows, falls under gravity, turns a little, bounces once on the top of a
  filled cell below the broken one, and shrinks and fades over 14 frames. With `drop`, a copy of the block a
  third of a cell wide hops out and bobs where the block was until the clip's end, resting on a filled cell below; with
  a `collector` in the frame it flies to that figure's origin over the clip's last eight frames (at most half the time
  after the moment), shrinking, and is gone at the end.
- *Place.* From the clip's start to the moment the block grows from seven tenths of the cell to its size, up from where it
  rests when the cell below holds a block (so it never floats), else from its middle; on the moment,
  where the world shows it, it is drawn a twelfth larger, and the frame after a thirty-sixth, then only the world draws it.
  With `puff`, six small pieces of its picture slide out from its lower edge and fade over 8 frames.
- Motion is drawn, never stored: the generated effects' `fastmath` and integer hashes of the clip's id and the cell,
  so every platform and both renderers draw the same pieces.

**Drawn.** In the carrier's place, after the layer's chunks, through the carrier's placement (the layer's transform,
its parallax, a movieclip around it): each crack stage, piece, drop and growing block is one `K_IMAGE | F_FACE` record
naming a rectangle of a palette picture (the frame on show of an animated block), never smoothed. A face's colour
multiplies its picture (box faces are white, so they are unchanged): the layer's shade, the block's tint and the clip's
opacity, as the world's own cells are drawn. Onion skins, the stage with effects switched off and movieclip documents draw
none of it. A frame names the pictures these records sample, as it names any picture.

**Edited.** `addBlockEffect({layer, kind, tick, length, cells, block, cracks, drop, collector, pieces, puff})` (`kind` `break`
or `place`; `cells` a rectangle `{x0, y0, x1, y1}` or a list of them, each at most 8 by 8 cells): one clip a rectangle from
`tick`, and the world edit (Break empties the cells, Place puts `block` in them) landed at `tick + length` as an edit
with Auto key on lands (a key there, the one on show copied, carried into later keys), the placed block and the cracks
(`cracks`, a palette entry) joining the palette, all one history step: one undo removes the clips and the key together.
The clips are written before the key, so a clip that outlasts the animation lengthens every layer that lasted as long and
the key finds them all there.
A clip lasts `length` and its aftermath: 14 frames for the pieces and 36 more with a drop (Break), 8 frames (Place).
Refused, with a message: a layer that is not a block layer, hidden or locked; Break where every named cell is empty;
Place without a block, or where every cell already holds it; a rectangle wider or taller than 8 cells; a `length` outside 1 to
600. Every other edit of the clip is the effects timeline's own (timing, switch, parameters, delete, copy, paste), and
none of them moves the key.

**In the interface** (`src/blocks/block-effects.mjs`, which `block-tools.mjs` calls).

- *The tools.* Place in Draw retains **Animated** in the stage header, with its length in **Frames** (3 by default).
  A click makes a Place clip and a world key; a drag adds one for each cell it crosses, all in one undo.
  A saved preference for legacy Animated Break no longer changes what the eraser does. Existing clips stay editable
  without an automatic conversion that might change the intent of a collector or a retimed visual.
- *The Effects panel.* With a block layer selected in Draw, or as the active layer with no figure selected, the panel's
  target is the layer: its clips are listed as any clips, each card leading with what it has (Break: **Pieces**,
  **Drop**, **Collected by**, a select of the figures on the frame and Nobody; Place: **Puff**), its timing the clip's own.
  The catalogue offers nothing for a layer, and the card has no Combine, Save as preset or Reset: the tools make these
  clips, which take no other effect and whose cells are the tool's. The layer's **Pictures** leaves the cracks out of its
  count, and **Use current pack** gives them the pack's own crack pictures with the blocks.
- *The timeline.* The clips lie in effect lanes under the layer's row while it is the selected layer, as a figure's clips
  lie under its own row while it is selected; their keys and timing are edited there as any clip's.

## Game art

Described in [GAME-ART.md](GAME-ART.md). Built: reading a game archive or a resource pack into a catalogue of
pictures, the store outside any project (desktop and browser), the sources (the installed game, the downloads, a
chosen pack), the service the interface calls to connect, list and read them, every mob of the game read with the
game in one connection, characters (a box model and one picture) made by the service from a mob in any look or from
a player's skin, with `source` `{pack, key, look, sha256}` or `{kind: 'own-skin', sha256}`
([GAME-ART.md](GAME-ART.md#characters)), items, blocks held as items and interface pictures made as figures the same
way, with `source` `{pack, key, sha256}` ([GAME-ART.md](GAME-ART.md#items-and-interface-pictures-as-figures)), and the interface that connects, lists and manages them
([In the Library](#in-the-library)). Placing a character, a mob, an item or a block copies the pictures it uses
into the project and records its `source`, so the project opens anywhere and a person can change pack later
(**Use current pack**).

## In the Library

The Library (`src/user-library.mjs`, [asset-library.md](asset-library.md)) has a third source, **Blocks**, after My
library and Community; its modules are `src/blocks/`, its styles `src/styles/features/blocks.css`.

**The source** lists, from the service's merged catalogue and without opening a picture but each pack's atlas, the
character cards, the mobs (the merged shapes), the items, the blocks and the interface pictures, in that order, each
group under its category's label (Building 126, Tools 99…); the crack pictures are not listed, the Break effect uses
them. Search keeps the entries that hold every word typed, in any order, by name, group or id; Show offers All and
the kinds that exist. The location row names the pack in use and the count; the ⋯ menu has **Game art…** (Settings
› Blocks) and the preview background. The not-official line ends the list. With nothing connected the source shows
one card: what it is, **Connect game art…**, *Use your skin…* (once the characters register it, below) and the
not-official line.

**The cards** are one listbox with one tab stop (`aria-activedescendant`; arrows, Home, End, Page Up and Down move
the selection; Enter activates; Shift+F10 opens a card's menu), three columns at the inspector's widths. A card's
picture is its cell of its pack's atlas, drawn at a whole number of device pixels per texel and never smoothed; an
interface picture is read on its own (64 kept). A mob's card and **Your skin…** show the figure itself, flat as the
stage draws it (the mob in its default look, the player a new character is: the game's Steve, or the app's plain
skin), turned 45° (a long animal, first seen from its side, turned 45° toward the viewer; chosen by eye on every mob of
the game among 0°, ±30°, ±45°, 90° and 135°), fitted to the thumbnail with a tenth of it as margin all round, so a
silverfish is not lost and the ender dragon not cropped. The engine's preview worker draws it
(`src/blocks/box-pictures.mjs`, `madeDocument` and `boxPictures`; the same drawing the skin dialog's preview uses),
two at a time, read back there as pixels ([engine/rendering.md](engine/rendering.md)), into a canvas the card keeps;
the last 96 are kept, and they go when the game art changes. A card shows its name at once and its picture when it is
drawn, at the same size, so nothing moves. Only the cards in the window ask, the newest first; an ask whose card has
scrolled away by its turn is dropped; and nothing is started while the list scrolls or for 150 ms after, because the
worker's drawing competes with the window's frames (drawn during a fling, they stalled it up to 430 ms). The drag
ghost copies the card's picture, a figure's too. Item and block cards show their atlas cell, the item's own flat
picture. Only the rows in sight and a margin exist (`src/ui/virtual-window.mjs`,
which Build's Structure uses too), in a pool of cards that only grows: a card keeps its entry while the entry stays
in view, and scrolling or typing rewrites cards and inserts none. An insertion makes the browser re-check every
`:has()` rule of the app's stylesheets and restyle much of the window, 4 to 14 ms a time, which a list of
thousands cannot pay on every step. Each option says its place in the whole list (`aria-posinset`, `aria-setsize`);
a card out of sight names nothing.

**What a card does** is its kind's: `registerCardKind(kind, {activate, drag, menu})` in `src/blocks/card-kinds.mjs`
(kinds `character`, `mob`, `item`, `block`, `ui`) says what a double-click or Enter does, what a drag to the stage
carries (`{name, insert(point)}`; the Library's drag recognises the card and calls `insert`) and which rows its ⋯
and right-click menu hold (a row without `run` is never offered). A kind nobody registered is quiet: selectable and
named, nothing on Enter, no drag, no ⋯. Two cards that need no game art open the Characters kind, **Your skin…** and,
where the build can look one up (`can.skinByName`), **Player name…**; they are listed once the `character` kind is
registered, and the character package says what they open.

**Connecting** is one medium dialog (`src/blocks/game-art-dialog.mjs`): the service's sources, one chosen (the game
installed on this computer when the desktop finds one, with a select when it finds several versions; otherwise the
download), the tick "I own Minecraft and want StykAnimate to use its art on this computer.", which Connect waits
for, a reminder that project files include the pictures used and that sharing needs permission, and the not-official line.
The browser cannot find the installed game, so that choice asks for the version's
`.jar` and says where it is. The progress shows in the foot with Cancel (which stops it); closing the dialog while it
runs moves it to the stage header's message slot as a task message with Cancel, and the result is said there
("1.21.5 is connected", with *Show* when the Library is not on Blocks). A failure says the service's cause and turns
Connect into its one way forward: *Choose another file…* when a file was not what it should be, *Game art settings…*
when the store is full, *Try again* otherwise. One connection runs at a time for the whole app
(`src/blocks/connection.mjs`), whoever started it.

**Settings › Blocks** (`src/blocks/blocks-settings.mjs`, built with Settings' row builders) lists the packs in
priority order, the top one winning where packs share a picture, each with its source and size; a pack moves by
dragging its handle or with Up and Down on it, and **Remove** asks first. *Add pack…* opens the dialog on a resource
pack; *Update from game* reads the newest installed version again (else downloads it again; a game from a picked
file is chosen again in the dialog), with its progress in the tab; *Show in folder* where the build can. **Turn
step** is the editor setting `blocksTurnSteps`, 8 (45°) or 16 (22.5°), the `steps` a new box figure starts with;
the character and turning packages read it. Then the storage used and its limit (the browser adds that it may clear
what it keeps) and the not-official line.

**Words.** The feature is called Blocks; "Minecraft" and "Mojang" appear only in the tick and the not-official line
(and in a host name a download failure reports).

**Measured** on the 1.21.5 game art (1,762 entries) in the desktop app on a 144 Hz screen: the source's first paint
130 to 180 ms from a cold start (reading the catalogue and the atlas), a keystroke in Search 2.5 to 6.5 ms of script
and its result in the next frame, and scrolling 120 px a frame through the whole list at 7.0 ms a frame (median; two
of 657 frames over 20 ms), drawing 0.75 ms a step. With the mobs drawn as themselves, measured on 2026-11-15 in the
desktop app (a window off-screen) with 1.21.5 and its 90 mobs (1,854 entries), against the same build with the
figures switched off (the glyph each mob card showed before), three runs each: a fling of 120 px a frame through the
mobs alone and through the whole list is unchanged, 6.9 ms a frame (median; 95th percentile 7.0 to 13.9 ms before
and after, at most one of 693 frames over 20 ms either way), and no picture is drawn during it. At rest, a screenful of
15 pictures costs about one frame of 25 to 35 ms each while they are drawn (the read-back; 14 to 16 frames over 20 ms, at most 76 ms), and once kept
a card scrolled back shows its picture in the frame it appears.

**Checks.** `tests/blocks-library.test.mjs` (the registry, the list's order, Show and Search, the layout and the
arrow keys, the pack order, the connection's words, hand-off and ways forward), `tests/virtual-window.test.mjs`, and
`npm run test:blocks-library` (`tests/blocks-library.browser.mjs`): a made-up game file connected through the dialog
after a failure, a change the store reports while the source reads it (read once that read ends, never left stale), browsing, Show, Search, a registered kind, 2,000 entries, and Settings' add, reorder, turn step
and remove; then a made-up game with its own skins and a made-up mob: the mob's card and Your skin… show the figure
(their colours read from the card's pixels), a fling through 240 mobs starts no picture and the last card gets its own
once the list rests, only the cards in sight are drawn, and the skin dialog offers the made-up default skin, chosen.
`tests/blocks-library.test.mjs` also states which cards show a figure and the bounded set they draw from (at most so
many at a time, the newest first, none for a card that left, none while paused, released on `forget`). Nothing of
the game is used.

## Measured against

A scene of 200 box characters of twelve parts: evaluation and geometry within 2 ms a frame, encoding within
1.5 ms, no allocation in a steady frame, and no worse than the sprites workload without a graphics card. A world
of a million cells: a paint step within 0.1 ms through the interface, a commit carried into nineteen later keys within
5 ms (the first after a document opens within 10 ms) with a patch under 2 KB, a 10,000-cell fill or its undo within 100 ms, at most 1 ms added to a seek, 8 MB of memory and about a byte a cell on disk.
The `blocks` workload and scenarios of `npm run perf` ([PERFORMANCE.md](PERFORMANCE.md)) measure them.

**Drawing a world, measured** (`blocks-world`: the busy scene before a 2,000 by 256 world of 85 chunks a key, twenty keys,
a darkened parallax wall; `npm run perf -- run --workload blocks-world`, 2026-11-14, two passes each, RTX 4070 SUPER and
software rendering (SwiftShader) on a machine other builds were loading):

| | Graphics card | No graphics card |
| --- | ---: | ---: |
| Play: frames delivered | 99.8% | 100% |
| Pan over the whole world zoomed out (every chunk on show, mean colours): frame as seen | 7.6 ms | 7.2 ms, picture 21 ms |
| Paint a stroke, a step a frame from the session's draft: frame as seen | 7.3 ms | 7.9 ms |
| A paint step through the interface (median, slowest; before steps crossed alone, below) | 0.54, 1.9 ms | 0.48, 1.9 ms |
| Publications while the stroke is drawn | 0 | 0 |
| The commit, carried into nineteen later keys (before it was made lighter, below) | 10 ms | 10 ms |
| Open the workload's JSON (15.7 MB, every key's chunks written out), save as `.styk` | 1.0 s, 0.24 s | 1.0 s, 0.64 s |

**With the tools** (`blocks.place`: a mouse stroke through the Place tool in Draw; `blocks.palette`: the palette holding 1,300
made-up blocks, typed into, changed in category and wheel-scrolled; `npm run perf -- run --workload blocks-world --scenario blocks`,
2026-11-15, two timed passes, RTX 4070 SUPER, beside `blocks.paint`, the editor's calls alone, in the same run; the machine under 20%
busy, a run of the commit before the change and one after it, back to back):

| | Place tool | Editor's calls |
| --- | ---: | ---: |
| Frame as seen during the stroke | 7.0 ms | 6.9 ms |
| Input to frame, 95th percentile | 8.4 ms | — |
| Interface thread a frame, 95th percentile | 1.8 ms (2.8 before) | 2.1 ms (3.0 before) |
| A paint step (median, slowest) | 0.053, 0.125 ms (0.367, 0.83 before) | 0.055, 0.66 ms (0.367, 1.05 before) |
| Paint steps sent in 1.5 s | 141 (one a frame) | one a frame |
| Publications while the stroke is drawn | 0 | 0 |
| The commit, carried into nineteen later keys | 2.7 and 2.8 ms (3.2 and 3.7 before) | 3.3 and 6.7 ms (3.6 and 9.0 before) |

The palette: frames as seen 6.9 ms, input to frame 16.1 ms at the 95th percentile, a keystroke's filtering at most 0.8 ms, a
draw of the grid's visible rows at most 5.5 ms, and no node inserted while typing, scrolling or changing category (the app's
tooltip, which writes its label as it shows, apart).

**Breaking, measured** (a scratch run outside the repository, 2026-11-15, RTX 4070 SUPER, the engine in Node on one thread as
`npm run perf -- engine` runs it, median of 15 rounds, two runs): the `blocks-world` workload with a hundred one-cell Breaks at
once in view (1,649 faces on the moment) built its frame (`EngineHandle.frame_info`) in 0.88 and 1.28 ms against 0.60 and
0.84 ms without them, and in 0.74 to 1.14 ms with their hundred crack stages; the same workload with a Particles burst of
1,700 records took 1.36 and 1.71 ms. A hundred breaks cost about a third of a Particles effect of as many records, and the
graphics card drew all three in the same time (`styk gpubench`: 0.22 to 0.23 ms at the median, 1,440 by 900 pixels).

A paint step is drawn in the next frame on both: the frame stays within one display period and nothing is published
until the commit. A step crosses into the engine as its arguments alone and answers its result alone (0.05 ms through the
interface; it was 0.37 to 0.47 ms while it crossed as an ordinary call, which reads the whole view and answers the session's
state); the commit, which carries the stroke into every later key, is within the 5 ms planned, but for the first commit after a
document opens (up to 7 ms here; 9 ms before), which does work once: its profile was too coarse to say exactly where, and the
session's first reading of the later keys' worlds is part of it. The targets
above are restated from these numbers: the 0.3 ms planned for a step was the session's own step, which is now the step through the
interface with room to spare ([engine/blocks.md](engine/blocks.md#editing) measures inside the session). Without a graphics card a frame covered in blocks costs what one picture covering it
costs (0.8 to 1.5 times in a release build on a quiet machine, [engine/rendering.md](engine/rendering.md#blocks)): the planned 1, 5 and 25 ms for 1,000, 20,000 and
200,000 visible cells on the processor cannot be held, because they are below what any picture over those pixels costs there;
what holds is "no more than a picture over the same pixels", and on the stage's processor path (a third of the pixels) a pan
over the whole world showed its picture within 21 ms.
