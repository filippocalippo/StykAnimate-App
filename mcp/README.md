# StykAnimate MCP server

A local, **opt-in** [Model Context Protocol](https://modelcontextprotocol.io) server that lets an AI agent drive stick-figure animations in StykAnimate headlessly: create a figure, pose a bone, add a keyframe and export a project. It runs the app's own document model and export pipeline, so the output is exactly what StykAnimate creates and opens — a project saved here opens in the app for further editing.

It lives in this directory and is **not** part of the desktop or web app builds. The app never starts it; you run it yourself and point an MCP client at it.

## Privacy and localhost-only

- The server binds to **localhost only**. It speaks MCP over **stdio** (standard input/output), the transport MCP clients use to talk to a local process — it opens **no network sockets** at all.
- It **never sends a project or any data off the machine.** Everything (the engine, the document, the export) runs in the process on your computer.
- It writes a file only where a tool explicitly asks it to (the `path` argument of the export tool).

This follows the app's rule that projects are processed on the person's machine. A desktop app that ships the server, or an endpoint that receives a project, would need an explicit product decision first.

## Requirements

- Node.js 22+
- A built engine (`npm run engine:build` in the repository root), because the server drives the Rust engine like the app's unit tests do.

## Run it

```sh
cd mcp
npm install
node src/server.mjs
```

The server starts on stdio and waits for MCP messages. It is the kind of server an MCP client launches for you (for example Claude Desktop, or the OpenAI Agents SDK). Configure the client to start:

```json
{
  "mcpServers": {
    "stykanimate": {
      "command": "node",
      "args": ["/absolute/path/to/repo/mcp/src/server.mjs"],
      "cwd": "/absolute/path/to/repo/mcp"
    }
  }
}
```

## Tools

| Tool | What it does |
| --- | --- |
| `stykanimate_create_figure` | Creates a stick figure (Blue by default) at an optional x/y and returns its id. |
| `stykanimate_set_bone_pose` | Sets the angle of one bone (segment) of a figure, in degrees, on the frame the playhead is on. |
| `stykanimate_add_keyframe` | Inserts a keyframe that captures the current pose at a tick. |
| `stykanimate_export` | Exports the animation as a `.styk` project and writes it to a path on the machine. |
| `stykanimate_list_figures` | Lists the figure types and their bone names (so an agent knows what to pose). |
| `stykanimate_timeline` | Shows the frame rate, the tick count, and the keys on the active layer. |

### An example

1. `stykanimate_create_figure` → `{figure_id: 2}` (Blue at the scene centre).
2. `stykanimate_set_bone_pose` with `{figure_id: 2, bone: "Left forearm", angle_degrees: 90}`.
3. `stykanimate_add_keyframe` with `{tick: 0}` — captures the first pose.
4. `stykanimate_set_bone_pose` with a different angle, `stykanimate_add_keyframe` at `{tick: 12}` — a second pose.
5. `stykanimate_export` with `{path: "/home/me/wave.styk"}` — the app opens it as an animation.

Bone angles are absolute screen angles in degrees: 0 points to the right, 90 down.

## Tests

The end-to-end flow (create figure → pose a bone → add a keyframe → export, then reopen the exported `.styk`) runs without a browser or GPU, headlessly on the engine:

```sh
cd mcp
npm test
```

`test/document.test.mjs` exercises the document tools directly; `test/server.test.mjs` drives them over the real MCP stdio protocol with the MCP client.

## How it works

`src/document.mjs` loads the engine in-process (no worker threads, exactly as the app's unit tests do), installs an engine owner on an `Editor` from the app's own `src/`, and runs every edit as an engine session call — the same path the app's interface uses (`src/engine/engine-owner.mjs`). Exports go through the engine's own project save (`makeProjectFile`). No second document model; no rendering pipeline is started, so no GPU is required.

## Adding a dependency

The server depends only on the official `@modelcontextprotocol/sdk` (MIT). Any new shipped dependency must have a GPL-3.0-or-later-compatible licence and be recorded in the repository's `THIRD_PARTY_NOTICES.md`.
