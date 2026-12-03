---
name: asset-atlas-mcp
description: Browse and download assets from an Asset Atlas catalog through its read-only stdio MCP server. Use to select a catalog, search and page through assets, inspect files, relationships, licenses, projects or collections, read collection covers, and safely materialize single-asset or collection ZIP downloads.
---

# Query Asset Atlas through MCP

Use the **Asset Atlas** MCP server (`game-database mcp`, stdio) for catalog queries and downloads. This skill is read-only. For any import, metadata edit, license edit, deletion, or other write, stop and use [asset-atlas-import](../asset-atlas-import/SKILL.md) or the appropriate operator-managed workflow.

## Connect to the intended catalog

`GAME_DATABASE_DATA_DIR` selects the catalog read directly by the MCP process. Confirm the intended catalog with the operator when it is ambiguous; do not guess from similarly named directories. Start or register the server with that environment variable set to the chosen data directory.

For a read-only connection, leave `GAME_DATABASE_MCP_IMPORT_ROOTS` unset or empty. The MCP transport is newline-delimited JSON-RPC over stdio and does not require the Web service. Initialize the connection before listing or calling tools. Prefer discovering the actual tool set with `tools/list` rather than assuming optional tools are available.

Do not start, stop, or reconfigure server processes unless the user explicitly asks. Do not use browser automation as a substitute for this catalog MCP.

## Find useful assets

Begin with `search_assets`. It accepts either a text query:

```json
{"name":"search_assets","arguments":{"query":"harbor buoy","limit":20}}
```

or a filter object:

```json
{
  "name": "search_assets",
  "arguments": {
    "query": {
      "kinds": ["model"],
      "tags_all": ["environment:coast"],
      "include_descendants": true,
      "min_rating": 4,
      "permission": "commercial"
    },
    "sort": "rating",
    "limit": 20
  }
}
```

Useful filters are `q`, `kinds`, `permission`, `tags_all`, `tags_any`, `tags_not`, `include_descendants`, `min_rating`, `favorite`, `collection`, and `collection_id`. Permission values are `commercial`, `personal`, `none`, and `unknown`. Use `list_tags` to discover exact tags and their separate asset `count` and `collection_count` totals. Do not infer a license from tags.

Read `items`, `total`, and `next_cursor` from `structuredContent` when available, otherwise parse the JSON in `content[0].text`. To continue, keep the query and sort unchanged and pass `next_cursor` as `cursor`. If the first call supplied `limit`, use the same limit on later pages. Stop when `next_cursor` is `null`. Limits are 1–200 and default to 48.

Avoid fetching every page when a narrower text, kind, tag, permission, favorite, rating, or collection filter will answer the request. Preserve returned asset IDs for inspection; names are not stable identifiers.

## Inspect an asset before choosing it

For a candidate asset ID, call:

- `get_asset` for the full catalog record, including the effective license, inheritance/source information, and model GLB status when available.
- `get_asset_files` for indexed file roles and physical paths. This returns metadata and paths, not file contents.
- `get_asset_relations` for indexed relationships involving the asset.
- `list_licenses` when license preset meanings or default permissions need clarification.

Treat the effective license and its exact statement as authoritative catalog metadata, but do not claim rights beyond it. Preserve attribution text verbatim. `purchased` is a local grant and is not transferred by a downloaded ZIP.

Projects are optional discovery aids: use `list_projects`, then `get_project_assets` with `project_id`, `offset`, and `limit`. Project asset pagination is offset-based, unlike cursor-based search.

## Discover collections when useful

Use collections when the user asks for a themed set, when a search result names a source collection, or when collection metadata and covers aid selection.

1. Call `list_collections` with optional name substring `q`, exact `tag`, or `permission`. It includes empty collections.
2. Call `get_collection` with the returned `collection_id` to read details and ordered cover descriptors.
3. Browse members with `search_assets` using `query.collection_id`; paginate normally.
4. If a cover is useful, call `get_collection_cover` with both the collection ID and a `cover_id` returned by `get_collection`. The result is an MCP image block.

Do not pass a cover ID from one collection with another collection ID.

## Download safely

`download_asset` and `download_collection` are read-only stdio tools. They return a ZIP as Base64 chunks; neither accepts an output path. Materialize bytes on the client with available filesystem and scripting tools rather than placing Base64 or binary data in the conversation.

Before downloading, choose a new destination path, ensure its parent exists, and refuse to overwrite an existing file. Keep one MCP connection open for the entire download because cursors refer to connection-local snapshots.

For one asset, start with:

```json
{"name":"download_asset","arguments":{"asset_id":42,"chunk_bytes":196608}}
```

For a collection, start with:

```json
{"name":"download_collection","arguments":{"collection_id":2,"chunk_bytes":196608}}
```

For every response:

1. Check transport/JSON-RPC errors and `result.isError` before reading the payload.
2. Read `result.structuredContent`, or parse `result.content[0].text` if necessary.
3. Verify that the returned asset or collection ID is the requested one and that `offset` equals the current local file length.
4. Base64-decode that chunk's `data` separately and append the decoded bytes at `offset`.
5. If `next_cursor` is non-null, call the same download tool on the same connection with the same ID, the returned cursor, and the same `model_format`. Continue until it is null.
6. Verify the final local length equals `total_bytes` before accepting the ZIP.

Delete the incomplete local file on any error, invalid Base64, ID/offset mismatch, interruption, or final-size mismatch. A cursor may be retried on the same connection while included records remain active. If the snapshot becomes invalid, restart without a cursor and recreate the destination. Do not concatenate Base64 strings before decoding.

The default chunk size is 12 KiB; valid sizes are 1–196608 bytes. Larger chunks reduce calls but can create bulky tool results. Use a smaller value when the client or conversation cannot safely handle the maximum.

For a collection, the repository helper performs these checks without exposing binary data in the conversation:

```sh
python scripts/download_collection.py 2 new-collection.zip --data-dir /absolute/path/to/catalog
```

It refuses to overwrite, keeps one stdio connection, validates offsets and size, and removes incomplete output. `--server` can select another built `game-database` executable. There is no bundled single-asset helper; use the same chunk algorithm with `download_asset` and local scripting/file tools.

## Original files versus GLB

Downloads default to `"model_format":"original"`. To substitute each model primary with its ready GLB, pass:

```json
{"model_format":"glb"}
```

Repeat the same value on every cursor call. For collection downloads, every included model must have a ready GLB or the tool fails before returning a partial ZIP. Inspect a model with `get_asset` when readiness matters. GLB substitution retains nonmodel members but does not rewrite engine scenes, scripts, or other file contents.

Downloaded ZIPs include `ATTRIBUTIONS.txt`; keep it with the exported files and preserve its statements. Archives also carry package metadata suitable for later import, but downloading does not grant a purchase or change the catalog. If the user wants the ZIP or any local files imported, switch to [asset-atlas-import](../asset-atlas-import/SKILL.md) and follow its write-enabled setup and license rules.

## Report results

Summarize the selected catalog, filters used, relevant asset or collection IDs, key file/relationship findings, effective license and attribution requirements, and any materialized ZIP path and verified byte count. Clearly report incomplete downloads or uncertain permissions rather than presenting them as successful or usable.
