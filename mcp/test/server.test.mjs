import test from 'node:test';
import assert from 'node:assert/strict';
import {mkdtempSync, existsSync} from 'node:fs';
import {tmpdir} from 'node:os';
import {join} from 'node:path';
import {fileURLToPath} from 'node:url';
import {Client} from '@modelcontextprotocol/sdk/client/index.js';
import {StdioClientTransport} from '@modelcontextprotocol/sdk/client/stdio.js';

const here = fileURLToPath(new URL('.', import.meta.url));
const server = fileURLToPath(new URL('../src/server.mjs', import.meta.url));

test('an end-to-end MCP round trip drives a stick figure animation', async () => {
  const transport = new StdioClientTransport({
    command: process.execPath,
    args: [server],
    cwd: fileURLToPath(new URL('..', import.meta.url)),
  });
  const client = new Client({name: 'stykanimate-mcp-test', version: '0.0.1'});
  await client.connect(transport);
  try {
    // list tools
    const tools = await client.listTools();
    const names = tools.tools.map(tool => tool.name);
    for (const expected of ['stykanimate_create_figure', 'stykanimate_set_bone_pose',
      'stykanimate_add_keyframe', 'stykanimate_export']) {
      assert.ok(names.includes(expected), `tool ${expected}`);
    }

    // create a figure
    const made = await client.callTool({name: 'stykanimate_create_figure', arguments: {x: 400, y: 300}});
    const figure = JSON.parse(made.content.find(c => c.type === 'text').text);
    const uid = figure.figure_id;
    assert.equal(typeof uid, 'number');

    // list figures to find a bone
    const listed = await client.callTool({name: 'stykanimate_list_figures', arguments: {}});
    const types = JSON.parse(listed.content.find(c => c.type === 'text').text);
    assert.ok(types.some(t => t.name === 'Blue'), 'has Blue');

    // pose a bone
    const posed = await client.callTool({name: 'stykanimate_set_bone_pose',
      arguments: {figure_id: uid, bone: 'Left forearm', angle_degrees: 90}});
    const pose = JSON.parse(posed.content.find(c => c.type === 'text').text);
    assert.equal(pose.bone, 'Left forearm');

    // add a keyframe
    const keyed = await client.callTool({name: 'stykanimate_add_keyframe', arguments: {tick: 0}});
    const key = JSON.parse(keyed.content.find(c => c.type === 'text').text);
    assert.equal(key.tick, 0);

    // export to a file
    const dir = mkdtempSync(join(tmpdir(), 'stykanimate-mcp-e2e-'));
    const out = join(dir, 'result.styk');
    const exported = await client.callTool({name: 'stykanimate_export', arguments: {path: out, name: 'E2E'}});
    const result = JSON.parse(exported.content.find(c => c.type === 'text').text);
    assert.equal(result.path, out);
    assert.ok(result.bytes > 0, 'exported bytes');
    assert.ok(existsSync(out), 'file exists');
  } finally {
    await client.close();
  }
});
