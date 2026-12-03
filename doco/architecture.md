# Asset Atlas Architecture

Asset Atlas indexes local models, textures, audio, shaders, and engine projects. People import, preview, and annotate assets in a browser; agents query the same catalog through MCP and can import from explicitly allowed locations. An asset can reference several files, a set of textures can form a material record, and users choose which assets belong to a collection.

## Runtime Entry Points

[One Rust executable](../backend/src/main.rs) provides these modes:

| Mode | Data flow |
| --- | --- |
| `serve` (default) | Browser to Axum `/api`, then to the store or indexer. The server also serves the compiled frontend, registered asset files, and thumbnails, and can watch scan roots for changes. |
| `index <directory>` | CLI to indexer to SQLite. It registers a scan root, waits for the job to finish, and prints the result without starting an HTTP server. |
| `mcp` | MCP client to the catalog over stdio. It opens SQLite directly. Optional import tools use the same indexer and collection storage, without starting HTTP or watching scan roots. |
| `model-glb-backfill <data> <progress>` | Explicit history processing with a durable plan and progress. Opens the existing database directly and does not run other catalog migrations. |

## Modules and Data Flow

- **Indexing.** The [indexer](../backend/src/indexer.rs) manages scan roots and jobs. [scan.rs](../backend/src/indexer/scan.rs) walks roots, compares files with existing records, and assigns project membership. [extract.rs](../backend/src/indexer/extract.rs) identifies formats and extracts metadata and dependencies. [view.rs](../backend/src/indexer/view.rs) uses those records to list files, resolve preview paths, and return project members.
- **Catalog storage.** The [store](../backend/src/store.rs) accesses SQLite through SQLx. The [catalog schema](../backend/src/store/schema.sql) covers assets, tags, collections, saved queries, and full-text search; the [index schema](../backend/src/indexer/schema.sql) covers scan jobs, file roles, and relationships. The [query compiler](../backend/src/query.rs) interprets text expressions, and the store combines them with structured filters. HTTP and MCP share active-only views and matching rules. The store owns Trash transitions and restore provenance; the indexer's purge service plans and validates files and journals in-progress deletion, with a cross-process file lock shared by scans.
- **Service interfaces.** The [HTTP API](../backend/src/api.rs) handles browsing, annotation, imports, and file access. [Admin routes](../backend/src/admin.rs) handle settings, cache, exports, and database backup and restore. The [catalog MCP server](../backend/src/mcp.rs) is read-only unless import roots are configured. Its write tools and the package HTTP routes share [import orchestration](../backend/src/imports.rs), [manifest and ZIP handling](../backend/src/imports/package.rs), and [cover validation](../backend/src/cover.rs). Playwright MCP drives the browser separately; it does not query the catalog directly.
- **Whole-catalog sharing.** [The share service](../backend/src/share.rs) stores upload offsets, tasks and import receipts in SQLite. `serve` owns its worker and ZIP transfers; write-enabled stdio MCP shares the import task store and sends file bytes through the recipient's Web HTTP API. The worker stages originals before publishing a copy of the active graph in one transaction. Successful shares use managed snapshot directories under `uploads/catalog-shares/`; `share-work/` holds expiring transfer data.
- **Model derivatives.** The [GLB queue and artifact resolver](../backend/src/model_glb.rs) take registered model revisions from the indexer. A bounded background worker generates validated GLBs; HTTP previews and MCP ZIPs resolve the same ready artifacts. Original-file access bypasses the derivative subsystem.
- **Browser UI.** The frontend uses React and TypeScript. [App.tsx](../frontend/src/App.tsx) manages navigation and search state and fetches results with React Query. The [gallery](../frontend/src/AssetGallery.tsx), [inspector](../frontend/src/Inspector.tsx), and [collections view](../frontend/src/Collections.tsx) display HTTP data. The browser previews models and textures. The [frontend entry point](../frontend/src/main.tsx) loads Astryx component styles and the Motion UI Neutral styles, and respects the user's reduced-motion preference.

## Deployment and Data Boundaries

When run from the source workspace, the catalog defaults to `data/catalog.sqlite3`. `GAME_DATABASE_DATA_DIR` selects the data directory. The web server, CLI, and MCP must use the same directory to see the same assets. Path imports leave originals in place. Uploads live under `uploads/` in the data directory; generated thumbnails live under `thumbnails/` and generated GLBs under `model-glb/`. Database backups do not include these external files.

`serve` listens on `127.0.0.1:4317` by default. Override it with `GAME_DATABASE_ADDR`. Vite builds the frontend to `frontend/dist/`; `GAME_DATABASE_WEB_DIR` can point the backend to a different build directory. The Vite development server proxies `/api` to the default backend address.

## Current Specifications

- [Asset Import, File Relationships, and Rescans](specs/asset-indexing.md)
- [Model GLB derivatives](specs/model-glb.md)
- [Catalog Search and Browsing](specs/catalog-search.md)
- [Licenses, permissions and attribution downloads](specs/licenses.md)
- [Asset Collections](specs/asset-collections.md)
- [Catalog Trash](specs/catalog-trash.md)
- [Manifest-based Collection Packages](specs/collection-packages.md)
- [Whole-Catalog ZIP Sharing](specs/catalog-sharing.md)
- [Asset Query MCP](specs/asset-query-mcp.md)

## Guides

- [Windows Setup and Operation](guides/windows-setup.md)
- [Linux and WSL 2 Setup](guides/linux-setup.md)
- [Development and Verification](guides/development.md)
