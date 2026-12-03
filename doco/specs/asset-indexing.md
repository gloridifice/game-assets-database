# Asset Import, File Relationships, and Rescans

## References and Copies

| Entry point | Behavior |
| --- | --- |
| `index <directory>` or adding a scan root | Indexes existing files in place. The job reports counts for scanned, added, updated, skipped, and missing files, plus a list of errors. |
| `POST /api/import/path` | Takes a path to a file or directory on the backend host. After scanning, it returns `rootId`, asset records, and counts. The request can also specify tags or a collection. |
| `POST /api/import/file?name=filename` | Takes file bytes, saves a copy under `uploads/` in the data directory, and indexes that copy. On success it returns the asset record. |

For [manifest-based imports](collection-packages.md), use **导入资产 → 合集包**, `POST /api/import/package` (ZIP body), `POST /api/import/package/path` (local path), or the MCP tool `import_collection_package`. A new whole-directory import at a root containing `meta.import.json` is rejected rather than accidentally scanning unlisted members. Ordinary archive uploads remain single assets; they are not implicitly unpacked.

### Interactive models

Supported model imports queue a [GLB derivative](model-glb.md) without blocking the source import. Interactive previews use the ready GLB; the file list and original downloads still use the registered source. Model card images are separate.

### Model card images

With `game-database serve` running, indexed GLB and glTF sources and FBX, OBJ, and Blender models with a ready GLB derivative get a transparent 384 × 384 lossy WebP (quality 80). Hand-authored `.previews/<stem>.png` files and curated preview URLs take precedence. Existing assets do not need to be reimported, and a browser does not need to be open. The service reconciles records on startup and five seconds after each batch, records attempts in SQLite `model_thumbnails`, and renders one model at a time. It uses the default pose, not an animation frame. Changed indexed primary or dependency files invalidate native thumbnails after scanning; thumbnails rendered from a derivative follow the ready GLB's checksum. Failed renders keep the generic icon and are retried after one hour or on a revision change; errors appear in the service log and the table's `error` column. Evicted WebPs regenerate on demand.

The rendering service needs Node on PATH, `frontend/scripts/render-model.mjs` and its `playwright-core` dependency (`npm ci` in `frontend/`), plus `model-thumbnail.js` in the built web directory (`npm run build`). Windows uses installed Chrome. Elsewhere install the matching Chromium (`npx playwright-core install chromium`) or set `GAME_DATABASE_CHROME_PATH` to a compatible browser executable. Run under a non-root account with Chromium sandbox and WebGPU or WebGL 2 support. Both the interactive preview and the thumbnail renderer prefer WebGPU, falling back to WebGL 2 when it cannot initialize. Browser WebGPU requires a secure context (HTTPS or localhost); the detail preview shows the active backend alongside the mesh count. The renderer uses a disposable browser context, uses the asset file endpoint for registered GLB/glTF sources and the ready GLB endpoint for converted models, caps fetched data at 128 MiB per model, and times out after 30 seconds. It never modifies the source model or includes generated images in collection downloads.

An asset ID identifies the catalog record, not a file path. The files view lists the `primary` file and known supporting files with their paths, roles, sizes, and missing status. The relationships view shows the source and target of each relationship. File-content endpoints serve only available files registered to the active asset and still at their registered location; a redirected path is not a valid replacement.

After indexing the full [Harbor sample](../../examples/Harbor/), the Godot project `Harbor Studies` lists `project.godot` as its primary file and links to `Tidal Caustics` through a `contains` relationship. The catalog also groups related textures into a material record named `Saltwood Boards` without copying those textures.

## Rescans and Manual Annotations

- A rescan counts unchanged files that do not need reparsing as `skipped`. If a changed file still resolves to the same asset, the scan updates its file information and preserves its ID, manual tags, rating, favorite status, collection membership, and manual relationships.
- If the primary file disappears and no other primary file is available, the catalog marks the record `missing` and preserves manual annotations. A missing asset can be relinked to an unregistered, indexable file in an enabled scan root. Relink will not overwrite another catalog record.
- To check preservation, index a copy of Harbor in an isolated data directory. Rate `Tidal Caustics` four stars, favorite it, and add `environment:coast/harbor`. Change only the PNG's modification time and rescan. A [search](catalog-search.md) for the parent tag and a minimum rating of four should still return the same asset with its annotations.

Rescanning or repeating an import does not restore an item from [Trash](catalog-trash.md). A purged primary path stays excluded from automatic discovery even when the file is retained. To index a retained original again, explicitly import that file or list it in an intentional manifest import; the new record receives a new ID.

Asset thumbnails and texture previews use pixelated enlargement when either original image dimension is below 128 pixels. For instance, a 16 × 256 strip qualifies; a 128 × 128 image does not. Thumbnails are derived files, not edits to the imported image.

Related tests: [indexing and relinking](../../backend/src/indexer/tests.rs) and [HTTP import, dependencies, and project membership](../../backend/src/api/tests.rs).
