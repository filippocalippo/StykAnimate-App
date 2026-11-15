import {messageError} from '../localized-error.mjs';
/** The game-art catalogue: its shape, the category rules, display names and default tints shared by the Java and
 * Bedrock readers (docs/GAME-ART.md). Pure data and functions: no pictures are decoded here. */

export const CATALOG_VERSION = 1;
export const BLOCK_CATEGORIES = Object.freeze(['Building', 'Natural', 'Wood', 'Stone', 'Ores', 'Plants', 'Coloured', 'Light', 'Redstone', 'Liquids']);
export const ITEM_CATEGORIES = Object.freeze(['Tools', 'Weapons', 'Food', 'Materials', 'Other']);
/** The name of the game's own skin a new player wears when the game is connected (docs/GAME-ART.md, "The game's own skins"). */
export const DEFAULT_SKIN = 'steve';
export const MOB_CATEGORIES = Object.freeze(['Animals', 'Monsters', 'Villagers', 'Water', 'Other']);

// The game's files carry no categories, so these are rules on the shape of an id, written for this app and checked
// against a real archive (docs/GAME-ART.md says how well they place it). Rules are tried in order and the first that
// matches wins, which is how an ore of redstone is an ore and a slab of oak is wood. A rule matches an id when one of
// its words is a whole word of the id (between underscores), or when one of its patterns matches. Ids no rule matches
// fall back to the last category of their kind and are listed in the catalogue's `unplaced`.
const words = list => new RegExp(`(?:^|_)(?:${list.trim().split(/\s+/).join('|')})(?:_|$)`);
const DYES = 'white|orange|magenta|light_blue|yellow|lime|pink|gray|light_gray|cyan|purple|blue|brown|green|red|black';
const BLOCK_RULES = [
  ['Building', /^potted_|^infested_|^chiseled_bookshelf$|portal$|^end_gateway$/],
  ['Liquids', /^(?:water|lava|bubble_column|powder_snow)$|_cauldron$/],
  ['Ores', /_ore$|^ancient_debris$|^raw_\w+_block$|^(?:coal|iron|gold|diamond|emerald|lapis|redstone|netherite|amethyst|quartz)_block$|^budding_amethyst$|amethyst_cluster$|_amethyst_bud$/],
  ['Redstone', words(`redstone repeater comparator piston observer dropper dispenser hopper lever button pressure_plate tripwire
    daylight_detector target note_block rail tnt sculk_sensor lightning_rod trapped_chest crafter slime_block honey_block`)],
  ['Light', words(`torch lantern glowstone shroomlight froglight campfire candle end_rod light beacon jack_o_lantern copper_bulb
    fire glow_lichen conduit`)],
  ['Stone', /bricks$|_tiles$/],
  ['Coloured', new RegExp(`^(?:${DYES})_(?:wool|carpet|concrete|concrete_powder|terracotta|glazed_terracotta|stained_glass|stained_glass_pane|banner|wall_banner|bed|shulker_box)$|^(?:terracotta|shulker_box)$`)],
  ['Plants', words(`sapling leaves flower flowers tulip dandelion poppy orchid allium azure_bluet oxeye_daisy cornflower
    lily_of_the_valley lily_pad rose_bush wither_rose peony lilac sunflower fern large_fern short_grass tall_grass short_dry_grass
    tall_dry_grass seagrass tall_seagrass bush vine vines kelp sea_pickle coral coral_fan coral_wall_fan fungus roots sprouts cactus
    sugar_cane bamboo wheat carrots potatoes beetroots stem attached cocoa sweet_berry_bush moss_carpet spore_blossom azalea dripleaf
    hanging_roots pitcher_plant pitcher_crop torchflower torchflower_crop petals eyeblossom chorus_plant chorus_flower nether_wart
    propagule wildflowers leaf_litter cactus_flower hanging_moss`), /mushroom$/],
  ['Natural', words(`dirt grass_block podzol mycelium nylium sand gravel clay snow snow_block ice packed_ice blue_ice mud moss_block
    sculk sculk_vein sculk_catalyst sculk_shrieker netherrack soul_soil soul_sand honeycomb_block bone_block dripstone_block
    pointed_dripstone farmland dirt_path obsidian bedrock end_stone magma_block sponge hay_block pumpkin melon mushroom_block
    mushroom_stem wart_block frogspawn turtle_egg sniffer_egg bee_nest cobweb resin_clump resin_block creaking_heart coral_block
    dried_kelp_block mangrove_roots dragon_egg`)],
  ['Wood', words(`planks log wood hyphae stripped oak spruce birch jungle acacia dark_oak mangrove cherry pale_oak crimson warped
    bookshelf barrel crafting_table chest lectern composter loom cartography_table fletching_table smithing_table beehive
    scaffolding ladder bamboo_mosaic bamboo_block jukebox`)],
  ['Stone', words(`stone cobblestone cobbled granite diorite andesite deepslate tuff basalt blackstone calcite quartz prismarine
    purpur bricks brick polished smooth chiseled cut mossy cracked sandstone gilded lodestone stonecutter furnace blast_furnace
    smoker grindstone`)],
  ['Building', words(`glass pane bars door trapdoor slab stairs wall fence chain copper grate iron_block anvil bed sign cauldron bell
    brewing_stand enchanting_table cake decorated_pot flower_pot head skull spawner vault respawn_anchor heavy_core barrier
    command_block structure_block structure_void jigsaw test_block test_instance_block item_frame end_portal_frame ender_chest`)],
  ['Building', /./],
];
const ITEM_RULES = [
  ['Other', /_spawn_egg$/],
  ['Tools', /_on_a_stick$|(?<!milk)_bucket$/],
  ['Materials', /_seeds$|^rabbit_(?:hide|foot)$|^fermented_spider_eye$/],
  ['Weapons', words(`sword bow crossbow trident arrow mace shield helmet chestplate leggings boots horse_armor wolf_armor
    firework_rocket wind_charge snowball fire_charge totem_of_undying end_crystal`)],
  ['Food', words(`apple bread beef porkchop chicken mutton rabbit cod salmon tropical_fish pufferfish potato carrot beetroot
    melon_slice cookie pumpkin_pie stew soup cake sweet_berries glow_berries honey_bottle dried_kelp chorus_fruit spider_eye
    rotten_flesh milk_bucket egg`)],
  ['Tools', words(`pickaxe axe shovel hoe shears flint_and_steel fishing_rod compass clock spyglass brush bucket lead name_tag saddle
    on_a_stick map bundle elytra ender_pearl ender_eye writable_book written_book goat_horn minecart boat chest_boat raft chest_raft
    trial_key`)],
  ['Materials', words(`ingot nugget dust diamond emerald coal charcoal lapis_lazuli quartz raw stick string feather leather paper book
    bone bone_meal dye slime_ball blaze_rod blaze_powder gunpowder flint clay_ball brick nether_brick ghast_tear magma_cream
    phantom_membrane prismarine_shard prismarine_crystals nautilus_shell heart_of_the_sea shard scute netherite_scrap wheat sugar
    seeds honeycomb ink_sac glow_ink_sac rabbit_hide rabbit_foot breeze_rod smithing_template pottery_sherd resin_brick
    disc_fragment nether_star experience_bottle fermented_spider_eye glass_bottle bowl nether_wart cocoa_beans pitcher_pod
    shulker_shell popped_chorus_fruit firework_star resin_clump dragon_breath`)],
  ['Other', words(`music_disc banner_pattern potion ominous_bottle sign hanging_sign painting item_frame armor_stand`)],
  ['Other', /./],
];
// Mobs: villagers and the mobs that share their shape, then those that live in water, then animals (a horse is one,
// whatever has become of it), then monsters.
const MOB_RULES = [
  ['Villagers', words('villager wandering_trader pillager vindicator evocation_illager illusioner witch'), /illager$/],
  ['Water', words('axolotl cod salmon pufferfish tropicalfish tropical_fish squid glow_squid dolphin turtle tadpole nautilus')],
  ['Animals', words(`pig cow mooshroom sheep chicken horse donkey mule llama trader_llama camel cat ocelot wolf fox rabbit parrot bee
    panda polar_bear goat frog armadillo sniffer strider bat happy_ghast`)],
  ['Monsters', words(`zombie husk drowned skeleton stray bogged parched wither creeper spider cave_spider enderman endermite silverfish
    slime magma_cube ghast blaze phantom vex ravager guardian elder_guardian shulker hoglin zoglin piglin piglin_brute zombie_pigman
    warden ender_dragon breeze creaking`), /_cube$/],
  ['Other', /./],
];
/** The category of a block, item or mob id, and whether a rule placed it (rather than the fallback). An item that no
 * item rule matches but a block rule does is a block in the hand (a flower, a door): Other, and placed. */
export function categorize(kind, id) {
  const first = rules => { for (let i = 0; i < rules.length - 1; i++) if (rules[i].slice(1).some(rule => rule.test(id))) return rules[i][0]; return null; };
  if (kind === 'block') { const category = first(BLOCK_RULES); return {category: category ?? 'Building', placed: Boolean(category)}; }
  if (kind === 'mob') { const category = first(MOB_RULES); return {category: category ?? 'Other', placed: Boolean(category)}; }
  const category = first(ITEM_RULES);
  return category ? {category, placed: true} : {category: 'Other', placed: Boolean(first(BLOCK_RULES))};
}

const SMALL_WORDS = new Set(['of', 'the', 'on', 'a', 'and', 'with', 'o', 'in', 'to']);
// Names are made from ids, which mostly read as a person would say them. These tables are this app's own wording for
// the few that do not: whole ids, then single words of an id that run several together or abbreviate one.
const NAMES = Object.freeze({
  jack_o_lantern: "Jack o'Lantern", evocation_illager: 'Evoker', zombie_pigman: 'Zombified Piglin', pigzombie: 'Zombified Piglin',
  mushroomcow: 'Mooshroom', lava_slime: 'Magma Cube', tropical_bucket: 'Tropical Fish Bucket', potion_bottle_drinkable: 'Potion',
  potion_bottle_empty: 'Empty Bottle', potion_overlay: 'Potion Overlay',
});
const WORDS = Object.freeze({
  tropicalfish: 'Tropical Fish', npc: 'NPC', tnt: 'TNT', darkoak: 'Dark Oak', polarbear: 'Polar Bear', elderguardian: 'Elder Guardian',
  skeletonhorse: 'Skeleton Horse', zombiehorse: 'Zombie Horse', zombievillager: 'Zombie Villager',
});
/** What a potion or tipped arrow does, where the id abbreviates or runs it together. */
const EFFECTS = Object.freeze({
  heal: 'Healing', harm: 'Harming', jump: 'Leaping', regen: 'Regeneration', slow: 'Slowness', swift: 'Swiftness', fireres: 'Fire Resistance',
  nightvision: 'Night Vision', slowfalling: 'Slow Falling', turtlemaster: 'the Turtle Master', waterbreathing: 'Water Breathing',
  infested: 'Infestation',
});
const DYE_WORDS = DYES.replace(/light_blue|light_gray/g, '').split('|').filter(Boolean).join('|');
// Bedrock packs name many pictures noun first (`egg_zombie`, `sign_birch_hanging`, `bundle_red`): each rule turns one
// shape of id into the order a person says it. What a rule captures is named as an id is.
const named = id => NAMES[id] ?? words_(id);
const effect = id => EFFECTS[id] ?? named(id);
const REORDER = [
  [/^(?:spawn_)?egg_(.+)$/, ([, mob]) => `${named(mob)} Spawn Egg`],
  [/^potion_bottle_(splash|lingering)$/, ([, kind]) => `${named(kind)} Potion`],
  [/^potion_bottle_(splash|lingering)_(.+)$/, ([, kind, what]) => `${named(kind)} Potion of ${effect(what)}`],
  [/^potion_bottle_(.+)$/, ([, what]) => `Potion of ${effect(what)}`],
  [/^tipped_arrow_(.+)$/, ([, what]) => `Arrow of ${effect(what)}`],
  [/^record_(.+)$/, ([, name]) => `Music Disc ${named(name)}`],
  [/^sign_(.+?)(_hanging)?$/, ([, wood, hanging]) => `${named(wood)}${hanging ? ' Hanging' : ''} Sign`],
  [/^(.+)_sign_item$/, ([, wood]) => `${named(wood)} Sign`],
  [new RegExp(`^(bundle|harness)(?:_(light_blue|light_gray|${DYE_WORDS}))?(?:_open_(back|front))?$`),
    ([, thing, colour, open]) => `${colour ? `${named(colour)} ` : ''}${named(thing)}${open ? ` (Open, ${named(open)})` : ''}`],
  [/^(.+)_dyed$/, ([, thing]) => `Dyed ${named(thing)}`],
  [/^map_(.+)$/, ([, kind]) => `${named(kind)} Map`],
  [/^minecart_(.+)$/, ([, what]) => `Minecart with ${named(what)}`],
];
/** An id's words named one by one: `diamond_sword` → `Diamond Sword`; digits after letters are a word of their own
 * (`stone_slab2` → `Stone Slab 2`). */
function words_(id) {
  return String(id).replace(/([a-z])(\d)/g, '$1_$2').split(/[_\s]+/).filter(Boolean)
    .map((word, i) => WORDS[word] ?? (i && SMALL_WORDS.has(word) ? word : word[0].toUpperCase() + word.slice(1))).join(' ');
}
/** A display name made from an id: `diamond_sword` → `Diamond Sword`, `egg_polarbear` → `Polar Bear Spawn Egg`,
 * `sign_birch_hanging` → `Birch Hanging Sign`, `jack_o_lantern` → `Jack o'Lantern`. */
export function displayName(id) {
  const text = String(id);
  if (Object.hasOwn(NAMES, text)) return NAMES[text];
  for (const [pattern, name] of REORDER) { const match = pattern.exec(text); if (match) return name(match); }
  return words_(text);
}

/** Ids are lower-case words; anything else in a pack is not a usable key. */
export const validId = id => /^[a-z0-9_.-]{1,96}$/.test(id);

// Colour maps are read from the pack where it has them. Water has no map in current versions; this default is used,
// as is a map's default when a pack lacks the map (a resource pack usually carries only what it changes).
export const DEFAULT_TINTS = Object.freeze({grass: '#91bd59', foliage: '#77ab2f', water: '#3f76e4'});
/** The place in a 256×256 colour map that the game uses for a block shown outside any biome (temperature 0.5,
 * downfall 1.0). */
export const COLOR_MAP_DEFAULT = Object.freeze({x: 127, y: 127});
/** Which colour map tints a block, by its id (null: none of them). The tint index in the block's model says *whether*
 * a face is tinted. */
export function tintMapFor(id) {
  if (/redstone|_stem$|^attached_/.test(id)) return null; // coloured by power or growth, not by a map
  if (/water|bubble_column/.test(id)) return 'water';
  if (/leaves|vine/.test(id) && !/cave_vines|weeping|twisting/.test(id)) return 'foliage';
  return 'grass';
}
/** A block whose picture is grey and coloured by the game even though its model has no tint index (water). */
export const tintedWithoutIndex = id => /^(?:water|bubble_column)$/.test(id);

/** `#rrggbb` → [r, g, b]. */
export const parseHex = hex => [1, 3, 5].map(i => parseInt(hex.slice(i, i + 2), 16));
export const toHex = ([r, g, b]) => '#' + [r, g, b].map(v => Math.max(0, Math.min(255, Math.round(v))).toString(16).padStart(2, '0')).join('');

/** Entries in the order a library lists them: kind, then category in its table's order, then name. */
export function sortEntries(entries) {
  const kindOrder = {block: 0, item: 1, ui: 2, effect: 3, mob: 4, skin: 5}, categoryOrder = new Map([...BLOCK_CATEGORIES, ...ITEM_CATEGORIES, 'Interface', 'Effects', ...MOB_CATEGORIES].map((c, i) => [c, i]));
  return entries.sort((a, b) => (kindOrder[a.kind] - kindOrder[b.kind]) || ((categoryOrder.get(a.category) ?? 99) - (categoryOrder.get(b.category) ?? 99)) || (a.name < b.name ? -1 : a.name > b.name ? 1 : 0) || (a.key < b.key ? -1 : 1));
}

/** Tolerant JSON: Bedrock packs commonly carry // and block comments and trailing commas. Returns undefined when the
 * text is not JSON even then. */
export function parseLooseJSON(text) {
  try { return JSON.parse(text); } catch { /* try without comments */ }
  let out = '', inString = false;
  for (let i = 0; i < text.length; i++) {
    const c = text[i];
    if (inString) { out += c; if (c === '\\') out += text[++i] ?? ''; else if (c === '"') inString = false; continue; }
    if (c === '"') { inString = true; out += c; continue; }
    if (c === '/' && text[i + 1] === '/') { while (i < text.length && text[i] !== '\n') i++; out += '\n'; continue; }
    if (c === '/' && text[i + 1] === '*') { const end = text.indexOf('*/', i + 2); i = end < 0 ? text.length : end + 1; continue; }
    out += c;
  }
  try { return JSON.parse(out.replace(/,(\s*[}\]])/g, '$1')); } catch { return undefined; }
}

const ERROR_MESSAGES = {
  'not-a-game-archive': 'errors.gameArt.thisFileIsNotAGameArchive',
  'not-a-resource-pack': 'errors.gameArt.thisFileIsNotAResourcePack',
  'too-large': 'errors.gameArt.thisGameArtIsLargerThanTheAppReads',
  cancelled: 'errors.gameArt.readingTheGameArtWasCancelled',
  'not-a-shapes-archive': 'errors.gameArt.thisFileHoldsNoMobShapes',
  busy: 'errors.gameArt.gameArtIsAlreadyBeingAdded',
  'source-changed': 'errors.gameArt.theSourceChangedWhileItWasRead',
  'no-room': 'errors.gameArt.thisBrowserNeedsMoreRoom',
  'not-in-this-build': 'errors.gameArt.onlyInTheDesktopApp',
  'unknown-source': 'errors.gameArt.thisIsNotAGameArtSource',
  'not-a-character': 'errors.gameArt.thisIsNotACharacter',
  'not-an-item': 'errors.gameArt.thisIsNotAnItem',
  'not-a-sprite': 'errors.gameArt.thisIsNotAnInterfacePicture',
  'not-a-skin': 'errors.gameArt.thisSkinIsNotInTheGameArt',
  'mobs-missing': 'errors.gameArt.theMobsCouldNotBeAdded',
  failed: 'errors.gameArt.theGameArtStoppedUnexpectedly',
};
/** A job's failure, with one of the codes above (docs/GAME-ART.md). */
export function gameArtError(code, params = {}) {
  const error = messageError(new Error(''), ERROR_MESSAGES[code], params);
  error.code = code;
  return error;
}
