/**
 * What the block tools load when they first need it, not at launch: the build reader (builds.mjs), the build reader's
 * palette-entry maker (structure-pictures.mjs, shared so a block painted and the same block brought in are one palette
 * entry) and the game-art picture decoder. These modules are also the game-art service's and the build worker's; on the
 * launch path they would split the app's launch files into more (tests/app-bundle.test.mjs holds them under 15), so the
 * tools reach them through this one module, imported lazily.
 */
export {readBuild} from './builds.mjs';
export {VIEWS} from './structure-blocks.mjs';
export {meanColor, paletteBlock} from './structure-pictures.mjs';
export {browserPictureDecoder} from '../game-art/pictures.mjs';
