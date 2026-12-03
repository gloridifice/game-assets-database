# Manifest-based collection imports

A package is a directory or ZIP containing a UTF-8 file named `meta.import.json` at its root. Each package describes **one collection**. Only `assets` entries become catalog assets. The importer does not scan siblings, infer members from file types, or recursively import dependencies. List any supporting file you want indexed. A cover is copied into the collection, not automatically added as a member.

The [Harbor selection example](../../examples/Harbor-selection/) can be imported as-is. The following is its entire manifest:

```json
{
  "version": 1,
  "name": "Harbor selection",
  "license": {"type":"Unknown","statement":""},
  "collection_tags": ["theme:coast"],
  "covers": ["cover.png"],
  "assets": [{ "path": "harbor.gdshader", "tags": ["water"] }]
}
```

`name` and `assets` are required; an empty `assets` list is valid. `version` defaults to 1. Tags and covers default to empty lists; unknown fields and unsupported versions are errors. Member `tags` and `collection_tags` are independent. `covers` is ordered. Paths must identify regular files, use `/`, and be relative to the **package root**, even when the manifest is in a subdirectory. Do not use drive letters, absolute paths, backslashes, `..`, directory entries or globs. Local file references must resolve inside the package and outside the data directory. ZIP references cannot select symlinks. If the manifest is missing or invalid, the importer returns an error instead of scanning the directory or indexing the ZIP as an asset.

`license` is optional on the collection and on individual `assets` entries. Existing manifests still work. Specify member licenses only for overrides. See [licenses and downloads](licenses.md) for inheritance, exact attribution text, and why package imports never confer a purchase.

## Send a package

- **Browser:** choose **导入资产 → 合集包**. Upload a ZIP or enter the absolute path of a directory/ZIP on the backend host. On success the browser opens the collection.
- **MCP:** enable [write tools](asset-query-mcp.md#opt-in-imports). Call `import_collection_package` with `{"path":"D:\\GameAssets\\Harbor"}` or point `path` at a ZIP. To use a different metadata file, add e.g. `"manifest":"plans/release.json"`. The MCP server must have filesystem access to `path`; a path on a remote client is not an upload.
- **HTTP, local path:** `POST /api/import/package/path` accepts the same `path` and optional `manifest` JSON fields. The normal web service is a trusted local application; MCP's allowed-root configuration applies only to stdio.
- **HTTP, ZIP bytes:** send the raw ZIP body to `POST /api/import/package`, not a JSON path, multipart form or Base64 string. Zip the **contents** of the directory so that `meta.import.json` is at the ZIP root. For example, with the web server running on its default port:

```powershell
$zip = Join-Path $env:TEMP 'harbor-selection.zip'
Compress-Archive -Path '.\examples\Harbor-selection\*' -DestinationPath $zip -Force
curl.exe --fail-with-body -H 'Content-Type: application/zip' --data-binary "@$zip" http://127.0.0.1:4317/api/import/package
```

All package transports return `collection_id`, `collection` (summary including `count`, `tags`, `cover_count`, `primary_cover_id`), and scan counts `imported`, `updated`, `skipped`. Use `search_assets` with `query.collection_id` to retrieve members. Imports are synchronous; this is not a job ID.

## What persists

- A nonempty package registers **one source** named after the collection. Folder imports reference originals; each manifest has its own source. Rescans use the last imported nonempty manifest list, not a directory walk. Editing the JSON alone does not change the source; reimport to update its scan list. Omitting a previously imported file does not delete its catalog record or collection membership. A separately configured recursive root is independent.
- A ZIP snapshot has one source regardless of the number of members. Reimport the same ZIP to consolidate older per-file roots in its managed snapshot, preserving asset IDs and annotations. Single-file roots outside managed ZIP storage cannot reliably be attributed to a legacy package and are not removed automatically.
- ZIP imports keep only selected member files under `uploads/packages/` in the data directory. Preserve that directory when backing up the catalog. Package copies are keyed by the **set of member paths and their bytes**: repacking with different timestamps or changing only tags/covers reuses the same files and asset IDs. A changed member set or content creates a new snapshot, not a destructive replacement.
- Same-name active collections are merged. Imports append tags, memberships, and new cover bytes; they do not delete existing metadata. Reimporting does not restore a trashed collection or member; restore it explicitly before merging again. Importing the same package twice does not duplicate its members or covers. Existing cover order and hand-curated ratings/favorites survive. The first cover of a new collection is its primary cover.
- Manifest structure, file references, and cover images are checked before indexing. Collection updates and member tags commit in one transaction. If a later scan or database operation fails, files already indexed may remain in the catalog; the error reports that boundary.

## Limits

At most 1 MiB of manifest JSON, 1,024 listed assets and 16 covers per import. Covers must decode as PNG, JPEG, or WebP, at most 8 MiB each, 8,192 pixels per side and 32 MiB of cover bytes combined. Use a single-disk ZIP (no ZIP64, no duplicate entry names) with stored or deflated members, up to 128 MiB compressed, 8,192 entries, 256 MiB per selected member and 512 MiB of selected member and cover bytes combined. Unlisted ZIP data is not inflated or persisted. For a larger package, use a local folder or split the selection into several additive imports.
