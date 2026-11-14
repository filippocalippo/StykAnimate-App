// A loopback stand-in for every host the desktop's game art sources contact (desktop/game-art-sources.cjs): the
// launcher's manifest and version descriptions, the client archive, GitHub's release API and release download with
// its redirect to the asset host, and the player profile, session and skin services. Each host is served under
// `/<host>/...`, as the sources address it when STYK_GAME_ART_SERVICES names this server. Nothing of the game is in
// here: the "client" and the "shapes" are bytes the server makes, and the skin is a picture of coloured blocks.
import { createHash } from 'node:crypto';
import { createServer } from 'node:http';
import { encodeRGBAPNG } from '../../src/drawing-png.mjs';

const sha = (algorithm, bytes) => createHash(algorithm).update(bytes).digest('hex');

/** Deterministic bytes that do not compress: a stand-in for an archive. */
export function madeBytes(size, seed = 1) {
  const bytes = Buffer.alloc(size);
  let state = seed >>> 0 || 1;
  for (let i = 0; i < size; i++) { state ^= state << 13; state ^= state >>> 17; state ^= state << 5; bytes[i] = state & 0xff; }
  return bytes;
}

/** A 64×64 (or 64×32) skin of flat coloured blocks. */
export function madeSkin(height = 64) {
  const pixels = new Uint8Array(64 * height * 4);
  for (let y = 0; y < height; y++) for (let x = 0; x < 64; x++) {
    const i = (y * 64 + x) * 4, block = (x >> 3) + (y >> 3);
    pixels.set([block * 37 & 255, block * 91 & 255, block * 53 & 255, 255], i);
  }
  return Buffer.from(encodeRGBAPNG(pixels, 64, height));
}

const PLAYER_ID = '0123456789abcdef0123456789abcdef';
const SLIM_ID = 'fedcba9876543210fedcba9876543210';
const SKIN_HASH = 'a'.repeat(64), SLIM_HASH = 'b'.repeat(64);

/**
 * Starts the stand-in. `state` can be changed while it runs: `clientMode` ('ok', 'stall' sends half the archive and
 * then nothing, 'drop' sends half and closes the connection once), `githubApi` ('ok' or 'limited'), `shapesRedirect`
 * (where GitHub's download redirects to), `profiles` ('ok' or 'limited'). `client` serves those bytes as the client
 * archive instead of made-up ones (a test's own archive, to unpack what it downloads). As on the real hosts, a page
 * may read every answer except GitHub's release download, so a browser test can download from the stand-in too.
 */
export async function startGameArtServices({ clientSize = 300 * 1024, shapesSize = 200 * 1024, client: clientBytes = null, shapes: shapesBytes = null } = {}) {
  const client = clientBytes ? Buffer.from(clientBytes) : madeBytes(clientSize, 7), shapes = shapesBytes ? Buffer.from(shapesBytes) : madeBytes(shapesSize, 11), other = madeBytes(client.length, 13);
  const skin = madeSkin(64), slimSkin = madeSkin(64);
  const tag = 'v9.8.7.6', assetName = `bedrock-samples-${tag}-full.zip`;
  const description = (id, bytes, sha1 = sha('sha1', bytes)) => Buffer.from(JSON.stringify({
    id, type: 'release', mainClass: 'net.minecraft.client.main.Main', releaseTime: '2030-01-02T03:04:05+00:00',
    downloads: { client: { sha1, size: bytes.length, url: `https://piston-data.mojang.com/v1/objects/${sha1}/client.jar` } },
  }));
  const descriptions = {
    '9.1': description('9.1', client),
    // States the hash of other bytes than the ones served: the download must not reach the page.
    '9.0-wrong': description('9.0-wrong', client, sha('sha1', other)),
  };
  // The wrong description's object is served with the client's bytes, so only the hash check can catch it.
  const objects = new Map([[sha('sha1', client), client], [sha('sha1', other), client]]);
  const versionEntry = id => ({ id, type: 'release', url: `https://piston-meta.mojang.com/v1/packages/${sha('sha1', descriptions[id])}/${id}.json`, sha1: sha('sha1', descriptions[id]), time: '2030-01-02T03:04:05+00:00', releaseTime: '2030-01-02T03:04:05+00:00' });
  const manifest = () => Buffer.from(JSON.stringify({ latest: { release: '9.1', snapshot: '9.1' }, versions: [
    versionEntry('9.1'), versionEntry('9.0-wrong'),
    { id: '9.0-elsewhere', type: 'release', url: 'https://example.com/9.0.json', sha1: 'c'.repeat(40) },
  ] }));

  const state = { clientMode: 'ok', githubApi: 'ok', shapesRedirect: null, profiles: 'ok', dropped: false };
  const requests = [], sockets = new Set();
  const send = (response, status, body, headers = {}) => response.writeHead(status, { 'content-length': body.length, ...headers }).end(body);
  const json = (response, value) => send(response, 200, Buffer.from(JSON.stringify(value)), { 'content-type': 'application/json' });

  /** A file with byte ranges, as the real hosts serve them. */
  function file(request, response, bytes) {
    const range = /^bytes=(\d+)-$/.exec(request.headers.range ?? '');
    const start = range ? Number(range[1]) : 0;
    const body = bytes.subarray(start);
    const headers = { 'content-length': body.length, 'accept-ranges': 'bytes', 'content-type': 'application/octet-stream' };
    if (range) headers['content-range'] = `bytes ${start}-${bytes.length - 1}/${bytes.length}`;
    response.writeHead(range ? 206 : 200, headers);
    return body;
  }

  const server = createServer((request, response) => {
    // As the real hosts: the game's and GitHub's API let a page read them; GitHub's release download does not.
    if (!/^\/(github\.com|release-assets\.githubusercontent\.com)\//.test(request.url)) response.setHeader('access-control-allow-origin', '*');
    const url = new URL(request.url, 'http://x'), [, host, ...rest] = url.pathname.split('/'), route = `/${rest.join('/')}`;
    requests.push({ host, route, range: request.headers.range ?? null, userAgent: request.headers['user-agent'] ?? null });
    if (host === 'piston-meta.mojang.com') {
      if (route === '/mc/game/version_manifest_v2.json') return send(response, 200, manifest(), { 'content-type': 'application/json' });
      const version = /^\/v1\/packages\/[a-f0-9]{40}\/(.+)\.json$/.exec(route)?.[1];
      if (version && descriptions[version]) return send(response, 200, descriptions[version], { 'content-type': 'application/json' });
    }
    if (host === 'piston-data.mojang.com') {
      const object = objects.get(/^\/v1\/objects\/([a-f0-9]{40})\/client\.jar$/.exec(route)?.[1]);
      if (object) {
        const body = file(request, response, object);
        if (state.clientMode === 'stall') { response.write(body.subarray(0, body.length >> 1)); return; }
        if (state.clientMode === 'drop' && !state.dropped) { state.dropped = true; response.write(body.subarray(0, body.length >> 1), () => setTimeout(() => request.socket.destroy(), 50)); return; }
        return response.end(body);
      }
    }
    if (host === 'api.github.com' && route === '/repos/Mojang/bedrock-samples/releases/latest') {
      if (state.githubApi === 'limited') return send(response, 403, Buffer.from('{"message":"API rate limit exceeded"}'));
      return json(response, { tag_name: tag, assets: [
        { name: `bedrock-samples-${tag}-min.zip`, size: 1e6, digest: `sha256:${'d'.repeat(64)}` },
        { name: assetName, size: shapes.length, digest: `sha256:${sha('sha256', shapes)}` },
      ] });
    }
    if (host === 'github.com' && route === `/Mojang/bedrock-samples/releases/download/${tag}/${assetName}`)
      return response.writeHead(302, { location: state.shapesRedirect ?? `https://release-assets.githubusercontent.com/github-production-release-asset/1/${assetName}?sig=made-up`, 'content-length': 0 }).end();
    if (host === 'release-assets.githubusercontent.com' && route === `/github-production-release-asset/1/${assetName}`) return response.end(file(request, response, shapes));
    if (host === 'api.mojang.com') {
      if (state.profiles === 'limited') return send(response, 429, Buffer.from('<html>Too many</html>'), { 'retry-after': '30' });
      const name = /^\/users\/profiles\/minecraft\/(\w+)$/.exec(route)?.[1]?.toLowerCase();
      if (name === 'blockbuilder') return json(response, { id: PLAYER_ID, name: 'BlockBuilder' });
      if (name === 'slimone') return json(response, { id: SLIM_ID, name: 'SlimOne' });
      if (name === 'plainone') return json(response, { id: '1'.repeat(32), name: 'PlainOne' });
      if (name === 'farskin') return json(response, { id: '2'.repeat(32), name: 'FarSkin' });
      return response.writeHead(204).end();
    }
    if (host === 'sessionserver.mojang.com') {
      const id = /^\/session\/minecraft\/profile\/([a-f0-9]{32})$/.exec(route)?.[1];
      const textures = { [PLAYER_ID]: { SKIN: { url: `http://textures.minecraft.net/texture/${SKIN_HASH}` } },
        [SLIM_ID]: { SKIN: { url: `http://textures.minecraft.net/texture/${SLIM_HASH}`, metadata: { model: 'slim' } } },
        ['1'.repeat(32)]: {}, ['2'.repeat(32)]: { SKIN: { url: `http://example.com/texture/${SKIN_HASH}` } } }[id];
      if (textures) return json(response, { id, name: 'x', properties: [{ name: 'textures', value: Buffer.from(JSON.stringify({ profileId: id, textures })).toString('base64') }] });
    }
    if (host === 'textures.minecraft.net') {
      if (route === `/texture/${SKIN_HASH}`) return send(response, 200, skin, { 'content-type': 'image/png' });
      if (route === `/texture/${SLIM_HASH}`) return send(response, 200, slimSkin, { 'content-type': 'image/png' });
    }
    send(response, 404, Buffer.from('not here'));
  });
  server.on('connection', socket => { sockets.add(socket); socket.on('close', () => sockets.delete(socket)); });
  await new Promise(resolve => server.listen(0, '127.0.0.1', resolve));
  return {
    origin: `http://127.0.0.1:${server.address().port}`,
    state, requests, client, shapes, skin, slimSkin, tag,
    clientSha1: sha('sha1', client), clientSha256: sha('sha256', client), shapesSha256: sha('sha256', shapes),
    close: () => { for (const socket of sockets) socket.destroy(); return new Promise(resolve => server.close(resolve)); },
  };
}
