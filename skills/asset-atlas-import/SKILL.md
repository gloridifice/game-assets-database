---
name: asset-atlas-import
description: Import game assets into Asset Atlas. Use for single-file imports, preparing a collection folder or ZIP with meta.import.json, assigning member tags and collection covers, or submitting and verifying an import through MCP.
---

# Import assets into Asset Atlas

For **one asset**, call `import_asset_path` with the file itself. For **a collection of files**, prefer `import_collection_package` with a manifest. Do not point a recursive directory import at a curated package: the manifest, not the directory contents, defines its members. Use `import_collection` inline only when the files are already indexed and the task is to attach existing asset IDs or update collection metadata.

## Before calling MCP

Use the **Asset Atlas** MCP server (`game-database mcp`, stdio), not the browser automation server. Check `tools/list` for the import tool. If it is missing, ask the operator to set `GAME_DATABASE_MCP_IMPORT_ROOTS` on the MCP process to an existing, trusted absolute directory and reconnect the client. Without it, the server is read-only. Multiple roots use `;` on Windows or `:` on Unix. `GAME_DATABASE_DATA_DIR` selects the target catalog; it is not an import root.

The path-import examples below show the `params` of `tools/call`: `name` selects the tool and `arguments` supplies its inputs. Replace the example paths with real paths **on the MCP server**, inside an allowed root and outside the catalog data directory. These stdio calls send paths, **not file bytes**, and do not need the web server.

## A whole-catalog share ZIP

If the ZIP has `catalog-share.json` instead of `meta.import.json`, use the [whole-catalog import flow](../../doco/specs/asset-query-mcp.md#import-a-whole-catalog-zip). It needs the recipient's Web service, sends ZIP chunks via HTTP, and waits for approval of the preview before creating copies. Do not send it to `import_collection_package` or confirm without the operator's approval.

## Record the license on every import

Call `list_licenses` first. Inspect the source's LICENSE, attribution file or supplied terms. Add a `license` object to a standalone asset or collection, not a license tag. Use a preset type or the actual custom license name. Copy the attribution into `statement` **verbatim**, including line breaks and credits. Do not invent a statement or infer rights from a filename, price, tag, or possession of a ZIP. Without reliable terms use `{"type":"Unknown","statement":""}`.

For a custom type specify `permission`: `commercial`, `personal`, `none`, or `unknown`. For `Proprietary`, use `personal` only with confirmed personal rights. Purchase is local: never claim `purchased:true` from an import. Only after operator confirmation use `set_asset_license` or `set_collection_license` for a local grant. Members inherit their original source collection dynamically; omit `assets[].license` unless the file has its own terms. Check `license_source`, `inherit_license` and the effective `license` after importing, especially when reusing an existing asset.

## One asset

```json
{
  "name": "import_asset_path",
  "arguments": {
    "path": "D:\\GameAssets\\Incoming\\bell.wav",
    "license": {"type":"Unknown","statement":""},
    "tags": ["audio:bell"],
    "collection": "Harbor sounds"
  }
}
```

Only `path` is required. `tags` mark the asset. To add it to a collection, pass either `collection` (a name) or `collection_id` (an existing ID), not both. The file is indexed **in place**: do not delete it after import. Check `errors`, then use a returned `asset_ids` entry with `get_asset` to confirm the record.

## A collection: prepare the package

Create one folder per collection. For example, under `D:\GameAssets\Incoming`:

```text
HarborPack/
  meta.import.json
  models/buoy.glb
  audio/bell.wav
  art/cover.png
  notes.txt
```

Write `HarborPack/meta.import.json` as UTF-8 JSON:

```json
{
  "version": 1,
  "name": "Harbor pack",
  "license": {"type":"Unknown","statement":""},
  "collection_tags": ["theme:coast"],
  "covers": ["art/cover.png"],
  "assets": [
    { "path": "models/buoy.glb", "tags": ["prop:buoy"] },
    { "path": "audio/bell.wav", "tags": ["audio:bell"] }
  ]
}
```

- `name` and `assets` are required. `assets: []` creates or updates a collection without adding members. `version` defaults to `1`; omitted tag and cover lists default to empty. Do not invent fields.
- List **each file to index** in `assets`, including any supporting files you want indexed. Each `path` must be a regular file relative to the **package root**, using `/`. No absolute paths, `..`, globs, or directory entries. `notes.txt` above is deliberately ignored.
- `collection_tags` apply only to the collection; `assets[].tags` apply only to that asset. `covers` is an ordered array of image paths. The first cover is primary for a new collection. A cover does **not** become a member unless also listed in `assets`.
- Before submitting, check that every listed file exists inside the package. A manifest may list up to 1,024 assets and 16 covers. Use decodable PNG, JPEG, or WebP covers, at most 8 MiB each. See the [package limits](../../doco/specs/collection-packages.md#limits) for larger batches.

## Submit the collection

**If the MCP server can read the folder**, send it directly:

```json
{
  "name": "import_collection_package",
  "arguments": { "path": "D:\\GameAssets\\Incoming\\HarborPack" }
}
```

The server reads `meta.import.json` at the root and references the original asset files. For a different manifest, add `"manifest": "plans/release.json"` to `arguments`. Even then, `models/buoy.glb` resolves from `HarborPack/`, **not** from `plans/`.

**If the MCP server can read a ZIP**, use the same tool with the ZIP's absolute path. Zip the **contents**, not the `HarborPack/` wrapper. From inside the example `HarborPack/` folder, this PowerShell command preserves the paths and leaves out `notes.txt`:

```powershell
Compress-Archive -LiteralPath 'meta.import.json','models','audio','art' -DestinationPath '..\HarborPack.zip'
```

```json
{
  "name": "import_collection_package",
  "arguments": { "path": "D:\\GameAssets\\Incoming\\HarborPack.zip" }
}
```

**If the files exist only on the client**, MCP cannot upload them. Stage the package in an approved server-visible location, or send the ZIP bytes to the intended Asset Atlas **HTTP** service. Use the root `meta.import.json` for a byte upload. For example, from `HarborPack/` in PowerShell:

```powershell
$server = 'http://127.0.0.1:4317'  # Replace with the operator-approved service address.
curl.exe --fail-with-body -H 'Content-Type: application/zip' --data-binary '@..\HarborPack.zip' "$server/api/import/package"
```

Send a raw ZIP body, not multipart or Base64. Keep the archive at or below 128 MiB. Exclude private drafts **before sending**: unlisted files are not indexed, but uploading the ZIP still transmits its contents. Unlike folder imports, ZIP imports retain server-side copies of the selected assets.

## Verify and retry

1. Check for an MCP error or `result.isError` (or a non-success HTTP status). On success, read `collection_id`, `collection.count`, `collection.cover_count`, and the `imported`, `updated`, `skipped` counts. These calls finish synchronously; the ID is not a scan-job ID.
2. Using the **returned** collection ID, call `get_collection` for tags and ordered covers, and `search_assets` with `query.collection_id` for members. On a fresh catalog the example yields **two members and one cover**. Use `get_collection_cover` with both `collection_id` and a returned `cover_id` to inspect the image.
3. Same-name collection imports **append**, not replace. Repeating an unchanged package does not duplicate members or covers. Removing an entry from the manifest does not remove it from an existing collection. If a scan fails partway through, some assets may already be indexed; correct the error and retry rather than deleting catalog records.

## Download a collection as a package

Both `download_asset` and `download_collection` include `ATTRIBUTIONS.txt` with effective statements grouped by file. Keep it with the files; missing statements are flagged rather than generated. Purchase status does not transfer with the ZIP.

Find the ID with `list_collections`. To save its ZIP, run `python scripts/download_collection.py <collection_id> <new-file.zip>` from the repository, using `--data-dir` if needed. The helper calls `download_collection` through read-only stdio; do not send an output path to the server or paste Base64 into the conversation. With another client, decode and append each chunk and pass `next_cursor` back until it is null. See the [download contract and archive contents](../../doco/specs/asset-query-mcp.md#download-a-collection).

A ready-to-import fixture is in [examples/Harbor-selection](../../examples/Harbor-selection/). For server registration, see the [MCP setup guide](../../doco/guides/windows-setup.md#connect-mcp-in-codex).
