# Security policy

## Supported versions

Security fixes go into the latest release. The desktop app updates itself, and the browser version at [app.stykanimate.com](https://app.stykanimate.com) always runs the latest build.

## Reporting a vulnerability

Please report security problems privately, never in a public issue or on Discord.

- **Preferred:** use GitHub's [private vulnerability reporting](https://github.com/filippocalippo/StykAnimate-App/security/advisories/new).
- **Or email** ale.ripreso@gmail.com with "StykAnimate security" in the subject.

Include the version and platform, what an attacker could do, and the steps or a file that reproduces it. You can expect an acknowledgement within a week. Please give us a reasonable chance to fix the problem before you disclose it publicly. We will credit you in the release notes if you'd like.

## Scope

In scope:

- **Opening files:** any way a crafted `.styk`, `.piv`, `.stk`, Stick Nodes file or image can run code, read or write files it shouldn't, or crash the app repeatedly.
- **The Electron app:** escaping context isolation or the preload API, and `stykanimate://` link handling.
- **Updates:** the update path and installers.
- **The browser build:** its service worker.

- **Game art:** in the desktop app, reading the installed game, downloading from the hosts below, and the game art store under user data; in the browser build, its download of the game and its game art store in the browser's storage; any way the page could reach a path, a host or a file outside them.

The website and community library service at stykanimate.com are maintained separately; report problems with them to the same address.

## What the app contacts for game art

Only when a person connects game art for Blocks, and only from the app's main process (the window cannot reach the network itself): `piston-meta.mojang.com` and `piston-data.mojang.com` for the game's version list and client archive; `api.github.com` and `raw.githubusercontent.com` for the files of Mojang's `bedrock-samples` release (each checked against its git hash), and `github.com` and its asset host `release-assets.githubusercontent.com` (or `objects.githubusercontent.com`) for that release's archive when GitHub's API asks to wait; and, for a skin looked up by player name, `api.mojang.com`, `sessionserver.mojang.com` and `textures.minecraft.net`, which receive the typed name and nothing else. No project or personal data is sent. [docs/GAME-ART.md](docs/GAME-ART.md#desktop) describes each request and its limits.

The browser build contacts only `piston-meta.mojang.com` and `piston-data.mojang.com`, when a person downloads the game there, and `api.github.com` and `raw.githubusercontent.com` for the mob shapes that come with it (the files of Mojang's `bedrock-samples` release, each checked against its git hash), from a worker; its content security policy allows exactly these four hosts besides its own origin (the desktop window's policy allows none). No project or personal data is sent. [docs/GAME-ART.md](docs/GAME-ART.md#browser) describes it.
