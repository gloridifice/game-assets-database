<div align="center">

# Asset Atlas

</div>

<div align="center">

English | [简体中文](readme/zh-CN.md) | [日本語](readme/ja-JP.md) | [Français](readme/fr-FR.md)

</div>

Asset Atlas is a browser-based catalog for finding, previewing, and organizing local game assets, with MCP access to the same library.

## Quick Start

### Deploy with an Agent

Paste this prompt into an agent that can run commands on your machine:

<details>
<summary>Show deployment prompt</summary>

```text
Help me deploy Asset Atlas on this machine:
https://github.com/gloridifice/game-assets-database.git

Before starting, ask me:
1. Which directory or drive should hold the database? (Default: game-assets-database/ in my home directory.)
2. Should Asset Atlas start automatically on boot? (Default: no.)
3. Do I have an existing Asset Atlas database to import? If so, ask for its directory. (Default: none.)
4. Should MCP be enabled? (Default: yes, read-only.)

Ask me to reply by number for any options I want to change, or say "use defaults". Wait for my reply before deploying.
Follow the repository's setup guide. Back up any existing database before migrating it.
If MCP is enabled, use the same data directory for MCP and the web server. When you're done, give me the local URL.
```

</details>

### Install

On Windows, [build Asset Atlas from source](#build-from-source), then run this from the repository root in PowerShell:

```powershell
.\target\release\game-database.exe serve
```

On Linux or WSL 2, follow the [Linux setup guide](doco/guides/linux-setup.md) and run `./target/release/game-database serve`.

Open <http://127.0.0.1:4317/>. Choose **导入资产 → 本地目录** (Import Assets → Local Folder), enter the path to your asset folder, and click **添加并扫描** (Add and Scan).

### Update

Back up the catalog, original files, and uploads before updating. Follow the [Windows upgrade guide](doco/guides/windows-setup.md#upgrade-an-existing-catalog) to stop the old processes, rebuild, and restart.

## Features

- Index models, textures, audio, shaders, and game engine projects without moving the original files.
- Search by keyword, tag, asset type, or rating, and save searches for later.
- Preview 3D models and textures, and play audio.
- Inspect an asset's source files, dependencies, and project memberships.
- Mark favorites and group assets into collections with custom covers.
- Import only the assets listed in a [collection manifest](doco/specs/collection-packages.md) from a folder or ZIP.
- Track [asset licenses](doco/specs/licenses.md) and include stored attribution in ZIP downloads.
- Query the same catalog through [MCP](doco/specs/asset-query-mcp.md) without running the web server. Local imports are opt-in.

## Build from Source

Install stable Rust, Node.js 24, and npm. From the repository root in PowerShell:

```powershell
npm --prefix frontend ci
npm --prefix frontend run build
cargo build --release --locked
```

For CLI help, run `.\target\release\game-database.exe --help`. For model conversion with Blender, see the [GLB setup guide](doco/guides/windows-setup.md#model-glb-conversion).

## Development

- [Development and verification](doco/guides/development.md)
- [Architecture and current specifications](doco/architecture.md)
- [Windows setup, troubleshooting, and MCP registration](doco/guides/windows-setup.md)
- [Linux and WSL 2 setup](doco/guides/linux-setup.md)
