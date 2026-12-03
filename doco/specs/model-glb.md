# Model GLB derivatives

A model keeps its original path, asset ID, collection memberships and license. A GLB derivative is not a second catalog asset. Raw file access and ordinary downloads still use the original.

## Conversion and preview

New FBX, OBJ, Blender, glTF and GLB records from path, file, package, CLI or MCP imports enter the same durable queue. Import success does not depend on conversion. CLI and MCP can queue work with the web service stopped. Starting the service does not queue historical records. A valid self-contained native GLB is served directly from its registered file, without re-encoding or copying it.

The viewer and inline collection preview read the ready GLB. They show `导入时转换失败` and a cause for a failed conversion. `重试转换` is required to clear a recorded failure: restarting, rescanning, changing the source or rerunning the history operation does not do so. A scan can refresh a ready derivative if the source or supporting inputs changed. A stale derivative is not served while its replacement is pending. Trashed assets and their downloads are hidden; restoring the same asset can expose its existing derivative again. Permanent deletion includes eligible owned derivative files, not retained indexed originals.

Conversions only follow local relative dependencies contained in the registered source root; for a single-file root that boundary is the file's parent. Missing dependencies and links, unsafe paths, external URIs and invalid binary results fail rather than substituting an unrelated same-stem file. Blender uses its FBX and OBJ importers and GLB exporter. glTF 2.0 is repacked, preserving its scene graph, materials and animation data. Limits include 256 MiB of inputs or output, 512 input files, and a two-minute Blender request timeout. FBX uses the Blender 5 binary importer. Blender files with linked libraries, unsupported cache, media or node-group data, or modifiers requiring evaluation outside the supported subset can be refused. Blender-specific effects that do not map to glTF are not promised to round-trip. No scripts or project files are rewritten. Thumbnail rendering remains a separate service.

## HTTP

Model details returned by `GET /api/assets/{id}` include `model_glb`. `GET /api/assets/{id}/model-glb/status` returns that status separately: `state` is `unavailable`, `pending`, `running`, `ready`, or `failed`, with `error` on a recorded failure and `revision` when ready. Unsupported or unqueued models have no derivative. `GET /api/assets/{id}/model-glb` serves only a ready artifact for an active registered ID (`model/gltf-binary`); otherwise it returns `404`. `POST /api/assets/{id}/model-glb/retry` queues a supported available source or requeues its failed derivative and returns `204`. The client does not supply a file path.

## MCP and history

The MCP `get_asset` tool includes model status. Standard ZIP downloads remain unchanged. The explicit `model_format: "glb"` [MCP variant](asset-query-mcp.md#download-a-collection) requires every model member to have a ready artifact. The web service is not required for MCP downloads of ready bytes.

Use the explicit, resumable [history backfill](../guides/windows-setup.md#model-glb-conversion) for existing models. It only targets active supported non-GLB records, never recodes existing native GLBs and does not apply the application catalog migration. Keep the saved work plan, event log and database backup together. GLB storage is separate from original files and should be included in filesystem backups when retaining derivatives.
