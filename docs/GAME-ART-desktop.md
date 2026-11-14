## Desktop

The desktop app finds the game a person installed, downloads what Blocks needs from the game's own servers, hands
those bytes to the page in chunks, and keeps what the page unpacked in a store outside every project. The main
process does all of it: `desktop/game-art-sources.cjs` (where the art comes from) and `desktop/game-art-store.cjs`
(where it is kept), reached through the calls below. The page's worker does the unpacking; nothing here reads an
archive's contents.

### The bridge

`window.stykDesktop` gains these calls (`desktop/preload.cjs`, handlers in `desktop/main.cjs`). Each is checked
in the main process; a version is named by its id, a pack by its store id, a file in a pack by its fixed name, and
no path crosses in either direction. A failure is an error whose message says the cause in the interface language
(message keys `desktop.gameArtSources.errors.*` and `desktop.gameArtStore.errors.*`).

| Call | Answer |
| --- | --- |
| `gameArtStatus()` | `{packs, bytes, limits: {total, pack}}`: the packs in priority order, first wins, each with its description |
| `findInstalledGame()` | `[{id, type, size, released, modified, sha1}]`, newest release first (below) |
| `beginGameRead(versionId)` | a read of that version's archive: `{token, size, maxChunkBytes, version, type, sha1}` |
| `beginDownload({kind: 'client', version?})` | a read of the client archive (the latest release when no version is named): `{token, size, maxChunkBytes, resumedFrom, version, type, sha1}` |
| `beginDownload({kind: 'shapes'})` | a read of the mob shapes archive: `{token, size, maxChunkBytes, resumedFrom, version, sha256}` (`version` is the release tag) |
| `pickPack()` | a native dialog for a `.zip` or `.mcpack`; `null` when cancelled, else a read: `{token, size, maxChunkBytes, name}` |
| `readSourceChunk(token)` | `{bytes, done, read, total, received}`; the last chunk also has `sha256`, the whole source's |
| `cancelSourceRead(token)` | `{cancelled}`; ends a read, and stops a download |
| `skinByName(name)` | `{name, slim, width, height, bytes}`: the player's skin as PNG bytes and whether the profile says slim arms |
| `beginPackWrite({kind, origin, label, version, sourceHash})` | `{token, limits: {pack, available}}` |
| `writePackEntry(token, name, bytes)` | `{written, bytes}`: one file of the pack (names below) |
| `finishPackWrite(token)` | the new pack's description with its `id` |
| `cancelPackWrite(token)` | `{cancelled}`; what the write stored is deleted |
| `readGameArt(packId, name)` | the file's bytes |
| `setPackOrder(ids)` / `removePack(id)` | the new status |

`readSourceChunk` and `cancelSourceRead` are the two calls beyond the list the plan named: a source must be read
and stopped somehow, and the existing file reads (`readFileChunk`) cannot wait for a download that is still arriving.

A read is acknowledged: the page asks for the next chunk (4 MiB at most) when it has handled the last. While a
download is still arriving, the call waits for the bytes; `received` is how much has arrived, the progress to show.
The last chunk is given only after the whole source matched its expected hash (the description's SHA-1 for the
game's archive, installed or downloaded; GitHub's SHA-256 for the shapes), so a page that reaches `done` holds
verified bytes. A read the page leaves alone for five minutes is closed.

### Finding the installed game

The standard launcher's folder: `%APPDATA%\.minecraft` on Windows; `~/.minecraft` and the Flatpak's
`~/.var/app/com.mojang.Minecraft/.minecraft` on Linux; `~/Library/Application Support/minecraft` on macOS
(untested). `STYK_GAME_INSTALL_DIR` replaces them (scripts and tests).

A version is a folder `versions/<id>/` with `<id>.json` and `<id>.jar`, and it is listed only when the archive has
exactly the size its description states for the game's client, so a modded launcher's patched archive is not
taken for the game's art. Each client is listed once (by its SHA-1), in this order: releases, snapshots, old
versions, then `modded` (a launcher or loader other than the game's own, or a version that inherits from
another), newest first within each. On the owner's computer this listed 1.21.5 and four modpacks whose folders
hold a client of their own, skipped a modpack's byte-identical copy of 1.21.5 and a folder holding only
`natives/`, and took 9 ms.

### Downloads

| What | From | Checked against |
| --- | --- | --- |
| The launcher's version list | `piston-meta.mojang.com/mc/game/version_manifest_v2.json` (at most 4 MiB) | |
| A version's description | the address the list gives, on `piston-meta.mojang.com` (at most 2 MiB) | the SHA-1 the list states |
| The client archive | the address the description gives, on `piston-data.mojang.com` (at most 128 MiB) | the size and SHA-1 the description states |
| Which shapes release is latest | `api.github.com/repos/Mojang/bedrock-samples/releases/latest` (at most 512 KiB) | |
| The shapes archive | `github.com/Mojang/bedrock-samples/releases/download/<tag>/bedrock-samples-<tag>-min.zip`, which GitHub answers with one redirect to `release-assets.githubusercontent.com` (or `objects.githubusercontent.com`) (at most 64 MiB) | the size and SHA-256 GitHub states for the file |

Every request is a GET over HTTPS to one of these fixed hosts, with the user agent `StykAnimate` and nothing about
the person or their projects. Redirects are refused, except GitHub's one redirect from a release download to its
asset host. Answers are size-bounded before and while they are read. A host that does not answer within 20
seconds, or stops sending for 30, is given up on with a message.

The shapes come from the release's small archive: 14.6 MB with every mob shape and texture, against 170 MB for
the full archive, and one request against about a thousand raw files (193 shape files and 929 entity pictures in
release v1.26.60.5, measured 2026-11-14). GitHub's API allows 60 requests an hour without signing in; when it
cannot say which release is latest, the app asks for the release pinned in `game-art-sources.cjs`
(v1.26.60.5, 14,590,018 bytes, its SHA-256 recorded there). The tag is given to the page as `version`, for the
pack's description.

A download is written to `<store>/downloads/<kind>.part` as it arrives (one per kind) and deleted once the page has
read it to the end. A download that broke off or was cancelled keeps what arrived: the next attempt at the same
file hashes it again and asks only for the rest (both hosts answer byte ranges). A file that does not match its
hash is deleted.

Measured on 2026-11-14 against the real services: the 26.3 client (41,483,720 bytes) downloaded and was verified
in 12.6 s; the shapes archive in 17.9 s; reading the installed 1.21.5 archive (29 MB) through the bridge took
49 ms.

### A skin by player name

Desktop only. The typed name, and nothing else, goes to `api.mojang.com/users/profiles/minecraft/<name>`; the
answer's profile id to `sessionserver.mojang.com/session/minecraft/profile/<id>`; the skin address that profile
gives must be on `textures.minecraft.net` and is asked over HTTPS. The answer is the PNG (64×64, or the older
64×32) and whether the profile says slim arms. A name is 1 to 16 letters, digits or underscores. Lookups run one
at a time and at most one a second; a name looked up in the last ten minutes is answered again without asking (16
names at most); a "too many requests" answer stops lookups for as long as the service asks (a minute when it does
not say).

### The store

`<user data>/game-art/` (`STYK_GAME_ART_DIR` replaces it for tests and scripts), outside Documents so it is never
synced, and outside every project:

```
index.json                    {"version": 1, "order": [packId, ...]}   first wins
packs/<id>/pack.json          kind, origin, label, version, sourceHash, bytes, counts, created
packs/<id>/catalog.json       the catalogue the page wrote
packs/<id>/t/<sha256>.png     each picture, named by its SHA-256
packs/<id>/geo/<shape>.json   each shape
staging/<token>/              a pack being written
trash/                        a pack on its way out
downloads/                    downloads in progress
```

A pack's description: `kind` is `game` (the game's own art), `shapes` (the mob shapes) or `pack` (a resource
pack); `origin` is `installed`, `download` or `file`; `label` is what the person sees (1 to 120 characters);
`version` the game version or release tag, or `null`; `sourceHash` the SHA-256 of the source the pack was
unpacked from (the last chunk's `sha256`). The store adds `bytes` (`total`, `pictures`, `shapes`, `catalog`),
`counts` (`pictures`, `shapes`) and `created`.

`writePackEntry` accepts exactly three kinds of name: `catalog.json` (JSON, at most 32 MiB), `t/<64 hex>.png` (a
PNG whose SHA-256 is its name, at most 4 MiB; the same picture written twice is kept once), and
`geo/<shape>.json` (JSON, at most 4 MiB; a shape id is lower-case letters, digits, `_`, `.` and `-`, starts with a
letter, digit or `_`, and is not a name Windows reserves). `readGameArt` accepts the same names and checks a
picture against its name as it reads it, so a damaged pack says so.

A write goes to `staging/<token>/`. Finishing it needs the catalogue, writes `pack.json`, renames the folder into
`packs/` and then writes the index, so a cancelled, failed or interrupted unpacking leaves no half pack; what an
interrupted one leaves in `staging/` or `trash/`, and a pack folder the index does not name, is removed when the
store next opens. A new pack goes to the top of the order. A pack of the same kind and source as one in the store
replaces it in its place when it finishes (under a new id), and the old folder is deleted. `removePack` takes the
pack out of the index, then deletes its folder. A write left without a call for ten minutes is cancelled.

Limits: 200 MiB a pack and 512 MiB for the whole store (pictures, shapes and catalogue as written), 50,000 files a
pack, 32 packs, two writes at a time. A write that would pass a limit is refused with a message that names it
("This pack needs more than 200 MB, the limit for one pack.", "Game art is limited to 512 MB in all. Remove a pack
to make room."); a full disk says so too. Downloads in progress are not counted: at most one client (128 MiB) and
one shapes archive (64 MiB) exist at a time.

### Checks

- `tests/game-art-store.test.mjs`: staging, cancelling, limits, order, replacing, removal, cleaning after a crash,
  and refusal of every name that is not the store's own.
- `tests/game-art-sources.test.mjs`: against `tests/support/game-art-services.mjs`, a loopback stand-in for every
  host (`STYK_GAME_ART_SERVICES=http://127.0.0.1:<port>` serves `https://<host>/<path>` as `/<host>/<path>`, and
  only a loopback address is accepted): a verified download, a wrong hash, a redirect to another host, a stall,
  continuing a broken download, cancelling, the installed game (made by the test), a chosen pack, and skin lookups.
- `npm run test:game-art:desktop` (`scripts/smoke-game-art.mjs`): every call above in a real window against the
  stand-in, an installed game the script makes and a scratch store, and a check that the window itself still
  cannot reach the network.

No file of the game is in any of them: the archives are bytes the tests make, and the skin is a generated picture.
