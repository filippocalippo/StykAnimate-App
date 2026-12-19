/**
 * StykAnimate MCP server.
 *
 * A local, opt-in Model Context Protocol server that lets an AI agent drive
 * stick-figure animations headlessly: create a figure, pose a bone, add a keyframe
 * and export a project. It runs the app's own document model and export pipeline
 * (see `document.mjs`), so the output is exactly what StykAnimate creates and opens.
 *
 * Privacy and the desktop lockdown: this server binds to localhost only and never
 * sends a project or any data off the machine. It is a separate, optional component
 * (`mcp/`); the desktop and web app builds do not start or ship it, and it opens no
 * sockets except the loopback stdio transport MCP uses. See `README.md` in this
 * directory for how to run it and how to connect an MCP client.
 */
import {McpServer} from '@modelcontextprotocol/sdk/server/mcp.js';
import {StdioServerTransport} from '@modelcontextprotocol/sdk/server/stdio.js';
import {z} from 'zod';
import {ensureEngine, AnimationDocument} from './document.mjs';

const server = new McpServer({
  name: 'stykanimate',
  version: '0.1.0',
}, {
  capabilities: {tools: {}},
});

await ensureEngine();

/** The one document the server edits. A tool call starts it on first use. */
let document = null;
function current() {
  if (!document) document = new AnimationDocument();
  return document;
}

server.registerTool('stykanimate_create_figure', {
  description: 'Create a stick figure in the animation and return its id. The figure is Blue, the app\'s starter figure, unless a name is given. Optional x/y place its origin (root) on the scene in pixels.',
  inputSchema: {
    name: z.string().optional().describe('The name of a figure type in the document ("Blue", the only built-in, when omitted).'),
    x: z.number().optional().describe('The figure origin\'s x in scene pixels.'),
    y: z.number().optional().describe('The figure origin\'s y in scene pixels.'),
  },
}, async ({name, x, y}) => {
  const uid = current().createFigure({name, x, y});
  return {content: [{type: 'text', text: JSON.stringify({figure_id: uid})}]};
});

server.registerTool('stykanimate_set_bone_pose', {
  description: 'Set the angle of one bone (segment) of a figure, in degrees, on the frame the playhead is on. Figures are Blue with bones named Torso, Head, Left upper arm, Left forearm, Right upper arm, Right forearm, Left thigh, Left lower leg, Right thigh, Right lower leg. Poses apply until the next keyframe; call stykanimate_add_keyframe to capture them.',
  inputSchema: {
    figure_id: z.number().int().describe('The figure id from stykanimate_create_figure.'),
    bone: z.union([z.string(), z.number().int()]).describe('The bone\'s name, or its 0-based index.'),
    angle_degrees: z.number().describe('The bone\'s angle in degrees (0 points to the right, 90 down).'),
  },
}, async ({figure_id, bone, angle_degrees}) => {
  const result = current().setBonePose(figure_id, bone, angle_degrees);
  return {content: [{type: 'text', text: JSON.stringify(result)}]};
});

server.registerTool('stykanimate_add_keyframe', {
  description: 'Insert a keyframe that captures the current pose of the scene at the given tick (frame), so later edits animate from it. Returns the tick.',
  inputSchema: {
    tick: z.number().int().optional().describe('The frame (0-based tick) to capture. The playhead is used when omitted.'),
  },
}, async ({tick}) => {
  const result = current().addKeyframe(tick);
  return {content: [{type: 'text', text: JSON.stringify(result)}]};
});

server.registerTool('stykanimate_export', {
  description: 'Export the animation as a StykAnimate project (.styk) and write it to a path on this machine. The saved project opens in the app for further editing.',
  inputSchema: {
    path: z.string().describe('The absolute path to write the .styk file to.'),
    name: z.string().optional().describe('The project name stored in the file (defaults to "Animation").'),
  },
}, async ({path, name}) => {
  const doc = current();
  const bytes = doc.saveProject(name);
  const {writeFile} = await import('node:fs/promises');
  await writeFile(path, bytes);
  return {content: [{type: 'text', text: JSON.stringify({path, bytes: bytes.length})}]};
});

server.registerTool('stykanimate_list_figures', {
  description: 'List the figure types in the document and their bones, so you know the bone names to pass to stykanimate_set_bone_pose.',
  inputSchema: {},
}, async () => {
  const types = current().figureTypes();
  return {content: [{type: 'text', text: JSON.stringify(types)}]};
});

server.registerTool('stykanimate_timeline', {
  description: 'Show the scene\'s frame rate, how many ticks it holds, and the keys on the active layer.',
  inputSchema: {},
}, async () => {
  const timeline = current().timeline();
  return {content: [{type: 'text', text: JSON.stringify(timeline)}]};
});

// Stop MCP on process exit; nothing else to clean up (the document lives in one process).
process.on('SIGINT', () => process.exit(0));
process.on('SIGTERM', () => process.exit(0));

const transport = new StdioServerTransport();
await server.connect(transport);
