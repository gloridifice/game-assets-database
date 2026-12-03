<div align="center">

# Asset Atlas

</div>

Asset Atlas catalogs local game assets so you can search, preview, and organize them in a browser or query the catalog through MCP.

## Quick Start

### Install

On Windows, [build from source](#build-from-source), then run this from the repository root in PowerShell:

```powershell
.\Start-AssetAtlas.ps1
```

Open the address the script prints. To try it without importing your own assets, follow the [Harbor sample walkthrough](doco/guides/windows-setup.md#try-the-harbor-sample).

### Update

Follow the [Windows upgrade guide](doco/guides/windows-setup.md#upgrade-an-existing-catalog) for an existing catalog.

## Features

- Index models, textures, audio, shaders, and engine projects without moving the originals.
- Search by keyword, tag, asset type, or rating, and save queries for later.
- Preview assets and inspect their files, dependencies, and project memberships.
- Curate favorites and collections with custom covers.
- Import a [manifest-based collection](doco/specs/collection-packages.md) from a folder or ZIP; only listed assets are indexed.
- Query the same catalog through MCP without the web server, or explicitly enable local import tools.

## Build from Source

Install stable Rust, Node.js 24, and npm. From the repository root:

```powershell
npm --prefix frontend ci
npm --prefix frontend run build
cargo build --release --locked
```

For CLI help, run `.\target\release\game-database.exe --help`.

## Development

- [Development and verification](doco/guides/development.md)
- [Architecture and current specifications](doco/architecture.md)
- [Windows setup, troubleshooting, and MCP registration](doco/guides/windows-setup.md)
