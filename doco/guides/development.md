# Development and Verification

## Local Development

Use the Cargo workspace at the repository root and the npm project and lockfile in `frontend/`. Edit UI source under `frontend/src/`; `frontend/dist/` is build output. See [Build from Source](../../README.md#build-from-source) for prerequisites.

For frontend development, run `cargo run --locked -- serve` in one terminal on the default port (`4317`). In a second terminal, run `npm --prefix frontend run dev` and open the address Vite prints.

## Change Checklist

- Start with the [architecture and current specifications](../architecture.md). When changing search semantics, check both HTTP and the asset query MCP. When changing response fields, check [frontend types](../../frontend/src/types.ts), callers, and fixtures.
- When changing the database schema, check compatibility with existing catalogs. Verify that a rescan preserves manual tags, ratings, and favorites.
- Keep frontend data fetching on React Query. Prefer existing components in [widgets.tsx](../../frontend/src/widgets.tsx) and [the vendored Astryx package](../../frontend/vendor/astryx/).
- Write project documentation in English. Use the [Doco workflow](../../.agents/skills/doco/SKILL.md) for current docs and explicitly tracked changes. Update architecture or specifications when the facts or contracts they describe change.

## Regression Tests

Treat `data/` as the real catalog. Test imports, rescans, backup and restore, and bulk edits against a temporary `GAME_DATABASE_DATA_DIR` with sample files. The integration fixture isolates its database and copies the synthetic Harbor assets in `examples/`. Linux and WSL 2 prerequisites are in the [Linux setup guide](linux-setup.md).

| Command | What it verifies |
| --- | --- |
| `cargo test --locked` | Rust queries, storage, indexing, and interfaces. |
| `npm --prefix frontend run build` | TypeScript checks and the Vite production build. |
| `npm --prefix frontend run test:ui` | The compiled frontend against a mock API. No backend is needed. |
| `npm --prefix frontend run test:e2e` | A fresh backend build serving the compiled frontend, with a temporary SQLite catalog, Harbor samples, and a random local port. |

When `frontend/dist/` is served by an existing installation, use a separate output directory. Run `node node_modules/typescript/bin/tsc --noEmit`, then `node node_modules/vite/bin/vite.js build --outDir <isolated-dir>` and `node node_modules/esbuild/bin/esbuild src/model-thumbnail.js --bundle --minify --outfile=<isolated-dir>/model-thumbnail.js` from `frontend/`. Do not append `--outDir` to `npm run build`: it applies to the last command, not Vite. Set `GAME_DATABASE_WEB_DIR` to the absolute isolated directory and run Playwright directly (`node node_modules/@playwright/test/cli.js test`) so the npm `pretest` hook does not rebuild `frontend/dist/`.

For browser behavior changes, run the relevant cases in [catalog.spec.ts](../../frontend/e2e/catalog.spec.ts) with `test:ui`. Use `test:e2e` for browser flows that depend on changed API contracts, indexing, or persistence, and run the relevant Rust tests for backend changes. Report mock-API and real-backend results separately when you run both.

Windows browser tests use Google Chrome. If a running server holds the debug executable open, set `$env:CARGO_TARGET_DIR = Join-Path $env:TEMP 'asset-atlas-e2e-target'` before running `test:e2e` from the same PowerShell session. If the fixture import reports `bad port`, rerun it to get a different port. Do not substitute the real catalog.

## Browser Verification

Use Playwright MCP to verify the page behavior affected by the change. For a catalog smoke check, search for a known asset, clear filters, then open its details and inspect its files and relationships. If the page does not load or you need to verify a specific backend build, see [Start and Check the Server](windows-setup.md#start-and-check-the-server).
