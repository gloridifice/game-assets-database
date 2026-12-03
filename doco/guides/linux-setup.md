# Linux and WSL 2 Setup

## Build and start

On Ubuntu 24.04, install `build-essential`, Git, current stable Rust, and Node.js 24 with npm. Build and run as a regular user from the repository root:

```bash
npm --prefix frontend ci
npm --prefix frontend run build
cargo build --release --locked
./target/release/game-database serve
```

Open <http://127.0.0.1:4317/>. Check the service with `curl -fsS http://127.0.0.1:4317/api/health`. To use another port, set `GAME_DATABASE_ADDR`, for example `GAME_DATABASE_ADDR=127.0.0.1:4318`. Keep the service on loopback unless you separately control who can reach it.

On WSL 2, put the checkout and catalog in the Linux filesystem (for example `~/asset-atlas` and `~/.local/share/asset-atlas`) rather than under `/mnt/c` or `/mnt/d`. You can still index Windows-mounted assets using their Linux paths. Trash can remove their catalog records but will retain the mounted files. See [physical deletion rules](../specs/catalog-trash.md#permanent-deletion).

## Model previews and thumbnails

- For background card thumbnails, install Chromium and its Linux dependencies: `cd frontend && npx playwright-core install --with-deps chromium`. Use the same regular account to install Chromium and run the service, or point `GAME_DATABASE_CHROME_PATH` to an existing compatible browser. The thumbnail worker uses Chromium's sandbox; do not run the service as root. If Chromium fails to start on Ubuntu 24.04, check the browser's user-namespace/AppArmor policy and use a browser installation allowed by that policy.
- To generate GLB derivatives, install Blender 5.x. Put `blender` on `PATH` or set `GAME_DATABASE_BLENDER` to its absolute executable path before starting the service. Run as a restricted account; staged model conversion is not a general Blender sandbox.

## Data, updates, and MCP

Set `GAME_DATABASE_DATA_DIR` to an absolute path to use a catalog outside the checkout. Back up the catalog, uploads and original files before updating. For a Windows-to-Linux transfer, export and import a [whole-catalog ZIP](../specs/catalog-sharing.md) instead of copying only the SQLite database: indexed paths are host-specific, and generated files are recreated locally.

For MCP, use the absolute path to `target/release/game-database` with argument `mcp`. Set `GAME_DATABASE_DATA_DIR` to the same directory used by `serve`. See [MCP configuration](../specs/asset-query-mcp.md).

## Verify on Linux

```bash
cargo test --locked
npm --prefix frontend run test:ui
npm --prefix frontend run test:e2e
python3 scripts/model_glb_verify.py target/debug/game-database "$(command -v blender)" frontend/dist
```

Run the tests as a regular user. The physical-deletion tests need a Linux filesystem supported by Trash; set `TMPDIR` to a directory on such a filesystem if your usual temporary directory is on an unsupported mount. The integration fixtures create their own catalog and do not use `data/`.
