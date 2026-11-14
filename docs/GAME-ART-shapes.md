<!-- The "Shapes" section of docs/GAME-ART.md, written beside it while that page was being started; join it there. -->

## Shapes

Every part of a character is a box whose faces are pictures (docs/BLOCKS.md). The game describes its mobs in
those terms already, in Bedrock Edition's geometry files, and this part of the reading turns them into **box
models**: the plain JSON a figure is built from, exactly the `_stykBox` fields of docs/BLOCKS.md with a list of
parts. It also carries the two player shapes as the app's own data and reads a player's skin, which work with no
game art connected. Everything here is pure functions on parsed JSON and decoded pictures, run in the extraction
worker; nothing reads a file, decodes a picture or touches the network.

| Module | What it does |
| --- | --- |
| `src/game-art/shapes.mjs` | geometry files to box models: `collectGeometries`, `resolveGeometry`, `geometryToBoxModel`, `convertGeometry` |
| `src/game-art/shapes-space.mjs` | the box model's space: rotations (`composeRotation`, `decomposeRotation`), the box layout (`boxFaceRects`) |
| `src/game-art/shapes-molang.mjs` | the part of the game's expression language its entity files use (`evaluate`, `namesIn`) |
| `src/game-art/shapes-catalogue.mjs` | mobs: names, choices, looks, standing pose, one picture per look (`readMobShapes`, `mobLook`, `composeLook`) |
| `src/game-art/player-shapes.mjs` | the classic and slim player shapes (`playerShape`) |
| `src/game-art/skins.mjs` | a skin picture checked, brought to the current layout and read for its arms (`readSkin`) |

### Where the shapes come from

A Bedrock resource pack: the vanilla one is Mojang's `bedrock-samples` release (the same download the feature
makes after the person's consent), or a pack the person chooses. The reading uses five folders of it:
`models/` (geometry; `models/mobs.json` holds the oldest shapes), `entity/` (client entity files: a mob's
pictures, shapes, animations and render controllers), `render_controllers/`, `animations/` and
`animation_controllers/`. The files may hold comments and trailing commas; the caller parses them leniently
(`parseLooseJSON` in `catalog.mjs`) and hands the objects over. Layered pictures are composed with the
catalogue's picture helpers (`over`, `scaleNearest` in `pictures.mjs`), TGA pictures decoded by its `tga.mjs`.

### Geometry to box model

- **Formats.** Every format the sample pack uses: 1.8 and 1.10 (`"geometry.name": {...}`, `texturewidth`,
  inheritance written `"geometry.child:geometry.parent"`) and 1.12 to 1.26 (`minecraft:geometry` with
  `description`). An identifier given twice keeps the newer format. A geometry that names no texture size is read
  as 64 × 64 unless the caller gives the picture's size, and says so (`textureSizeAssumed`).
- **Inheritance.** A child starts as a copy of its parent (followed up to 16 levels; a missing parent or a loop is
  refused). A bone the child names that the parent has is merged: the child's fields win and its cubes are added,
  an exact copy of an inherited cube once (a sheep's fleece is added to its sheared body). A bone marked `reset`
  replaces the parent's (an enderman's long arms).
- **Space.** The game's front is −Z and its space is the mirror image of ours, so a point keeps X and Y and
  negates Z, and a rotation `[rx, ry, rz]` becomes `[rx, −ry, −rz]` in the model's `Rz · Ry · Rx` convention.
  The pictures confirmed this for every mob (the trial below): fronts face the viewer at facing 0, a figure at
  facing 90 looks to the viewer's right, spider legs bend down and back.
- **Bones** become parts, parents before children, with their pivot and rotation (the part's `rest`). Bone names
  do not depend on case, as in the game (an item bone may name `leftArm` for a bone called `leftarm`). A bone's
  `mirror` and `inflate` apply to its cubes that do not set their own. `neverRender` bones draw nothing; a bone
  that draws nothing, holds nothing and carries nothing is left out, its children handed to the nearest kept
  ancestor. `bind_pose_rotation` turns the bone's own cubes about its pivot and not its children, which is what
  makes the old quadruped shapes stand (their legs are placed for an unturned body).
- **Cubes.** `origin` and `size` move into the model's space; a cube's `rotation` and `pivot` (default its
  centre) carry over. Two rotations about different points fold into one about a moved pivot. Box `uv` stays a
  box layout with its `mirror`; a cube without `uv` is laid out from [0, 0], as the game does. Per-face `uv` maps the game's names onto the model's: `north` front, `south`
  back, `east` the character's right (the game's box layout puts it first), `west` left, `up` top, and `down`
  bottom turned the right way up (the game stores it upside down relative to the box layout); a missing
  `uv_size` is the face's own size; the game mirrors only box layouts.
- **Second layers.** A cube a little inflated (up to half a texel more) over a cube of the same box on the same
  bone becomes `layer: 1` at the size of the cube under it; so does a child bone that holds nothing but such
  overlays (a humanoid's hat, jacket, sleeves). Each such layer is written right after the cube it lies on, since
  the engine lays a second layer on the closest first-layer cube before it. Any other inflation is applied to the
  box's size, and its box layout, laid out from its own size, is written out face by face when the inflation
  changed its whole texels.
- **Pictures inside the texture.** The engine leaves out a figure whose face pictures leave the texture, so every
  picture that covers a texel is brought inside: one wholly beyond an edge moves back by whole texture sizes, as the
  game's repeating sampler reads it (a flat sprite's back face); one across an edge is left out
  (`faceOutsideTexture`), with the cube written face by face. A face that covers no texel (a plane's edge) is kept
  as it is.
- **Nodes.** Bones that hold items (`rightItem`, `leftItem`, `held_item`, …) become nodes named `Right hand`,
  `Left hand`, `Held item`, with ids `rightHand`, `leftHand`, `heldItem`. Locators that are places to join a
  figure (hands, seats) become nodes; the game's other locators (leash points, particle emitters, camera roots)
  are left out.
- **Hidden parts.** A look may hide bones (a saddle, a chest); their cubes and their children's are left out.
- **Rig.** The game keeps a humanoid's head, arms and legs as separate roots, with the body hanging from the neck.
  A root body with legs standing below it and a head centred on its top or arms at both sides of its upper half
  (none taller than it) takes the head and arms as its children and turns about the centre of its lower face, so
  a figure bends at the waist (`rigged`). The current mobs already have a hierarchy; only older shapes need this.
- **Standing bodies.** Some newer four-legged shapes (the trial found four) keep their body box on end, with the
  head in front of it, and the game lays it down in its own code, which no file records. A part whose unturned
  boxes are together tallest along Y, with a child's box beyond its front (beside its lower three quarters) and
  either another beyond its back or two hanging wholly below it, has its boxes turned a quarter turn about X at
  its pivot, as the game's old quadruped bodies are (`laidDown`).
- **Ends.** A part's `end`, where a person grabs it, is the centre of the end face of its main box (the largest)
  that lies farthest from its pivot, among the faces across the box's longest side (all six when they tie, as for
  a head): the top of a head, the hand of an arm, the tip of a tail or wing, the foot of a leg, the snout of a
  four-legged head. A part without a box reaches for its farthest child; a node's end is its pivot.
- **Names and ids.** Ids are the bone names made safe and unique. Names split and capitalise them ("rightArm" is
  "Right arm"); numbered legs are named by where they stand when that is clear ("Front left leg", or "Right leg
  1…4" from the front), other numbered bones are numbered from 1.
- **Placement.** The lowest point of the rest pose (every rotation applied) is put on Y = 0, unless it is within
  a twentieth of a texel already. X and Z keep the game's centre, which is the mob's position.
- **Output.** Numbers rounded to six decimals, no −0; every object built in a fixed key order, per-face uv in the
  order front, back, right, left, top, bottom, locators by name: the same input gives the same bytes whatever the
  order of keys in the files.
- **Limits** (`SHAPE_LIMITS`), within the engine's (docs/engine/boxes.md): 256 bones and 256 parts with the
  nodes, 64 cubes in a part, 1,024 in a shape, a texture of at most 1,024 texels a side, coordinates within
  ±4,096, 16 levels of inheritance. Beyond them, or with nothing left to draw, conversion throws a `ShapeError`
  with a code (`missingGeometry`, `missingParent`, `inheritanceLoop`, `tooManyBones`, `tooManyParts`,
  `tooManyCubes`, `textureSize`, `coordinate`, `nothingToDraw`); it never returns half a model. Every model the
  sample pack gives (749: each option of each mob, each geometry, both player shapes) meets every rule the engine
  applies when it reads a box figure.
- **Warnings** come with every model, one object per finding: `textureMeshes` and `polyMesh` (what the model
  cannot hold, left out per bone: only the bow, crossbow and spear items use them), `badCube`, `cubeWithoutUV`,
  `faceOutsideTexture`, `unnamedBone`, `duplicateBone`, `missingParent`, `parentLoop`, `textureSizeAssumed`,
  `rigged`, `laidDown`.

### Mobs and their looks

`readMobShapes({entities, renderControllers, animations, animationControllers, geometries})` lists the mobs of a
pack. A mob is listed once under `mob/<id>` (the id without its namespace), from the entity file with the newest
`min_engine_version`; an id ending in `_v2` replaces the id without it. Its `name` is made from the id as the catalogue
names blocks and items ("Zombie Villager"); its `kind` is `mob` when the game gives it a spawn egg and `other` for the rest (projectiles,
vehicles, the armour stand). The entity file names the mob's pictures and shapes; its **render controllers** say
which it draws, through the game's expressions:

- **Choices** are the queries and variables those expressions read, with the values that change what is drawn:
  toggles (`query.is_baby`, `query.is_sheared`, `query.is_saddled`, `query.is_chested`, `query.is_tamed`, …)
  and lists (an array index: a horse's coat and markings, a villager's biome and profession, a llama's carpet,
  the warm and cold variants). Each list option is named after the picture it picks ("Farmer", "Warm"). A value
  that draws the same as the default, or nothing (a spectator, a mob drawn in a menu), is not offered. A choice
  is `{id, name, kind: 'toggle' | 'list', default, options: [{value, name?}]}`: `default` is the value a look
  has when nothing is chosen (a query's resting answer, or what the entity's scripts make a variable).
- **A look** (`resolveLook`, `mobLook(mob, context, selection)`) evaluates the controllers with the selection,
  every other query at rest (0, except full health, alive, on the ground), the entity's own scripts first. An array
  index the scripts work out from the entity's properties (a climate, which only the game's server knows) starts
  at its array's first picture. The mob is the first controller that draws a whole shape, its own
  (`Geometry.default` or the baby's) before another. Controllers over the same shape add their pictures on top,
  bottom first: a villager's biome, profession and level, a horse's markings and armour, a saddle. A controller
  that hides every part adds nothing (a level badge on a baby). Its part rules hide bones (the last rule whose
  pattern, `*` a wildcard, matches a bone wins).
- **Overlay shapes.** A controller that draws another shape (a skeleton's clothes, a drowned's outer layer, a
  slime's outer body, a breeze's wind) is merged onto the main shape's bones of the same name, so its slightly
  larger copies become second layers. When it wears its own picture, that picture gets a region below the main
  one, and the overlay's texture coordinates move down with it. `mobLook` returns `pictures:
  [{layers, at: {u, v}, size: {w, h}}]`; `composeLook(look, decoded)` composes each region's layers and stacks
  the regions into **one picture** at the finest density any of them has, so a character is one texture.
- **Composing.** `composeLayers` draws each layer over the ones before it with straight alpha, every layer
  brought to the size of the largest by nearest texel. Some of the game's pictures keep a tint mask in their
  alpha instead of transparency (a sheep's wool 255 to be dyed, its skin 1 to 16; a tamed cat or wolf; dyed
  leather armour): a picture with a twentieth or more of its visible pixels at alpha 16 or less and almost none
  between 17 and 254 is drawn opaque wherever it is not clear. Tints themselves (dyed wool, leather, a tropical
  fish's colours) are not applied: those parts show their undyed picture.
- **Standing pose.** The animations the mob always plays (its `animate` scripts, and the state its animation
  controllers settle in from their first, following each transition the resting state allows) are evaluated at
  their start; their **rotations** are added to the bones' (`this` is the geometry's value, so `"45 - this"`
  sets 45). That stands a spider's legs, crosses a villager's arms, raises a zombie's, levels a wolf's body.
  Their `position` and `scale` are left out: drawn, the offsets the files give put a parrot's feet below its
  body and a wolf's head beside it, while every shape reads right without them.

The Molang reader understands numbers, strings, `query.*`/`q.*`, `variable.*`/`v.*`, `temp.*`, `context.*`,
`math.*` (degrees for the trigonometry), `this`, `Texture.*`, `Geometry.*`, `Material.*`, `Array.*[…]` (an index
wraps), `! - * / + - < <= > >= == != && || ?? ?:`, assignments, blocks and `return`. A query or function it is
not given is 0. Sources longer than 4,096 characters or nested deeper than 64 are refused; parsed forms are kept
in a cache of 512.

### Player shapes and skins

`playerShape('classic' | 'slim')` is the player as a box model written here from the skin layout: Body (turning
about the waist), Head and the two arms as its children, a hand node at the centre of each arm's lower face, the
two legs from the hips, and a second layer over every box (`layer: 1`). Slim arms are three texels wide and half a
texel lower, as in the game.

`readSkin(picture)` takes a decoded picture and returns `{picture, arms, legacy, scale}`. It accepts 64 × 64,
the old 64 × 32 layout, and whole multiples of either up to 1,024 wide. An old skin is brought to the current
layout as the game does it: the right leg and arm copied to the left mirrored, an old hat area with nothing clear
in it cleared. The first layer is made opaque, as the game draws it; the second keeps its alpha. Arms are slim
when the columns a slim arm leaves unused (behind each arm) are clear in both arms (nine in ten of their pixels);
an old skin is classic. A picture that is not a skin is refused with a message key: `errors.skins.notAPicture`,
`errors.skins.notASkinSize` (`{width, height}`), `errors.skins.skinTooLarge` (`{width, max}`),
`errors.skins.emptySkin`.

### The trial

Before the engine draws box figures, every shape of the game was drawn through these modules by a flat projector
written for the trial (orthographic, nearest texel, back faces left out, parts ordered by the depth of their
centres, no shading, second layers at the size of the face under them) at sixteen turns, four tilts at each of
four facings, and a rig view of pivots and ends. The tools and their output stay outside the repository with
the downloaded samples (nothing of the game is committed); `report.md` there holds the per-mob verdicts. Against
`bedrock-samples` 1.26.60.5:

- 243 geometries in 194 files: 232 convert; the other 11 hold only what the model cannot (`texture_meshes`: the
  bow, crossbow and spear items held in a hand).
- 180 entity files list 122 entities: 90 mobs and 32 others. All 90 mobs' default looks and all 137 variants
  drawn (babies, coats, professions, saddles, chests, sheared) convert; 3 of the others have no shape of their own.
- Judged from the pictures: 82 of the 90 mobs read right at every turn and tilt, 6 have a small flaw and 2 are
  wrong (below); of all 227 looks, 202 are right, 20 have a small flaw and 5 are wrong. The player shapes are right
  with a classic, a slim and an old 64 × 32 skin.
- What the engine must draw, from the same 90 mobs: boxes turned by any angle (49 boxes in 22 mobs, 18 of them off
  the 22.5° steps), parts turned at rest (281 in 62 mobs), per-face pictures larger or smaller than their face,
  mirrored box layouts, second layers, fractional positions and sizes, and textures that are neither square nor a
  power of two (64 × 32 to 128 × 448). Ordering parts by the depth of their centres gave no visible fault.

### What is not right yet

- **Poses the game sets in code.** The ender dragon's neck and tail are placed by the game each frame, so its head
  stands apart from its body (wrong); the cat's and ocelot's second tail segment floats behind them (the game
  raises the first at run time); the wolf's tail stands straight up. Nothing in the files records these.
- **Tints.** A tropical fish's colours (wrong: almost white), dyed wool, leather armour and collars show undyed.
- **Blocks the game draws on a mob in code**: the snow golem's pumpkin, the mooshroom's mushrooms.
- **Glowing and animated pictures** are drawn as plain pictures (a spider's eyes, an enderman's; the breeze's wind
  is a still, faint streak; the charged creeper's energy is a choice that draws only its shape).
- Shapes made of a single textured quad (`texture_meshes`) are left out; the mobs do not use them.

### Not built yet

Where the box models and composed pictures are stored, the Library's Blocks source, building a figure from a box
model (the engine's command), and the skin dialog are later packages (docs/BLOCKS.md).
