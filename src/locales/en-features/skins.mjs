/** Player skins (src/game-art/skins.mjs): why a picture cannot be used as a skin. */
export default Object.freeze({
  "errors.skins.notAPicture": "This file could not be read as a picture.",
  "errors.skins.notASkinSize": "This picture is {width} × {height} pixels, so it is not a skin. A skin is 64 × 64 pixels (64 × 32 for an older skin), or a larger multiple of that.",
  "errors.skins.skinTooLarge": "This skin is {width} pixels wide. Skins up to {max} pixels wide can be used.",
  "errors.skins.emptySkin": "This picture has nothing where a skin's head and body go, so it is not a skin.",
});
