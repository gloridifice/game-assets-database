# Asset Query MCP

`game-database mcp` exchanges newline-delimited JSON-RPC messages over stdio. Clients call `initialize` before using `tools/list` to discover tools and `tools/call` to invoke them. The default tool set is read-only. Imports require explicit configuration. They query the catalog selected by `GAME_DATABASE_DATA_DIR` directly. Only whole-catalog share imports require the web service for ZIP bytes and background work. See [Windows setup](../guides/windows-setup.md#connect-mcp-in-codex) for registration. Playwright MCP is separate and drives the browser.

| Task | Tool and result |
| --- | --- |
| Search assets | `search_assets` accepts a `query` string or filter object and returns `items`, `total`, and `next_cursor`. |
| Inspect an asset | Pass the returned `id` as `asset_id` to `get_asset`, `get_asset_files`, or `get_asset_relations` for the catalog record, file list, or relationships, respectively. The file list includes roles and disk paths, not file contents. |
| Find tags | `list_tags` returns `tags` with separate `count` and `collection_count` values for assets and collections. |
| Browse projects | `list_projects` returns project records. `get_project_assets` takes `project_id`, `offset`, and `limit` to list project members. |
| Browse collections | `list_collections` accepts optional `q` and `tag` filters and includes empty collections. `get_collection` takes `collection_id` and returns details and ordered `covers`. Use `search_assets` with `query.collection_id` to page through members. |
| Read a cover | `get_collection_cover` requires `collection_id` and a `cover_id` belonging to that collection. It returns `type: "image"`, `mimeType`, and Base64-encoded `data`. |

`list_licenses` returns presets; `get_asset` and `search_assets` return the effective license and its inheritance/source settings. Filter `search_assets.query.permission` or `list_collections.permission` by `commercial`, `personal`, `none` or `unknown`. Write-enabled servers also expose `set_collection_license` and `set_asset_license` for explicit local edits. See [licenses](licenses.md).

Agent browsing sees only active records. Trashed asset, project and collection IDs are not available through lookups, covers, files, relations, search, or downloads. There are no MCP Trash tools; move, restore, and permanent deletion use the browser or [Trash HTTP API](catalog-trash.md).

## Download a collection

`download_collection` is a **read-only stdio** tool. Find the ID with `list_collections`, then request the first ZIP chunk:

```json
{"name":"download_collection","arguments":{"collection_id":2}}
```

Read `result.structuredContent` (or parse the JSON in `content[0].text`). Base64-decode **each** `data` value separately and append its bytes at `offset` in a client-side ZIP. While `next_cursor` is not `null`, repeat the call on the **same connection** with the same `collection_id` and `"cursor":"<next_cursor>"`. Stop on `isError`, not just a transport error. The final length must equal `total_bytes`. `chunk_bytes` defaults to 12 KiB and accepts 1–196608 bytes. Each successful new download replaces the connection's previous temporary snapshot; a cursor can be retried while the collection and included assets are still active. If any go to Trash, restart the download without a cursor. The tool never takes an output path or requires import roots or HTTP.

To save a file without putting binary data into an agent conversation, build the release executable and run the bundled stdio client (Python 3.8+):

```sh
python scripts/download_collection.py 2 tiny-factory.zip
```

Use `--data-dir` to select the catalog or `--server` to select another executable. The script refuses to overwrite an existing file and removes incomplete downloads.

For a single asset call `download_asset` with `asset_id` instead of `collection_id`, following the same chunk protocol. Both ZIPs include `ATTRIBUTIONS.txt` with the original attribution text and corresponding file paths. Downloading a ZIP does not transfer a local purchase grant.

Both tools default to `model_format: "original"`. Pass `"model_format":"glb"` to substitute each model primary with its current [GLB](model-glb.md), in the same ZIP directory and with the same stem. Repeat the same `model_format` with every cursor. If any model is not ready, the error lists its ID and name; no partial ZIP is returned. Case-insensitive file and file/directory conflicts fail instead of overwriting. Nonmodel members and their files are retained; sidecars used only by replaced models are not emitted. Manifest, inventory (including emitted sizes and checksums) and attribution use the exported paths. File contents such as engine scenes and scripts are not rewritten.

**ZIP contents:** `meta.import.json` contains the collection name/tags, ordered cover paths, and primary member files with their tags. `collection.json` inventories every member by ID, name, type, rating, favorite, description, tags and registered file roles. Indexed supporting files (e.g. model buffers or maps for a generated PBR material) are included without making them independent collection members. Reimport uses only `meta.import.json`: it is not a restore of ratings, generated material records or unlisted dependencies. Siblings and unindexed dependencies are never collected by walking directories. Directory-only or unindexed members, missing/changed files, unsafe names or exceeded [package limits](collection-packages.md#limits) fail the download before any ZIP bytes are returned. Rescan or relink changed files, then restart. An empty collection still downloads its manifest, metadata and any covers.

## Opt-in Imports

Set `GAME_DATABASE_MCP_IMPORT_ROOTS` on the MCP server to one or more existing absolute directories (separated by `;` on Windows, `:` on Unix). Unset or empty means no write tools are listed or callable. Paths, including sources for covers selected by asset ID, must resolve within an allowed root, outside the catalog data directory. Existing member IDs can be attached without reading their files. No HTTP server is needed. See [registration](../guides/windows-setup.md#connect-mcp-in-codex).

| Tool | Example arguments and result |
| --- | --- |
| `import_asset_path` | `{"path":"D:\\GameAssets\\ship.glb","tags":["prop"],"collection":"Harbor"}` indexes a regular file or directory. Specify at most one of `collection` (name) and `collection_id`. Returns `root_id`, `total`, `asset_ids` (first 20), `imported`, `updated`, `skipped`, `errors`, and, if requested, `collection_id`. |
| `import_collection` | `{"name":"Harbor","collection_tags":["coast"],"members":[{"asset_id":42}],"covers":[{"path":"D:\\GameAssets\\cover.png"}]}` creates or reuses a name, or pass an existing `collection_id` instead. `members` may use asset IDs, files, or directories. `covers` accepts local image paths or asset IDs. Tags and covers are additive, never propagated to members. |
| `import_collection_package` | `{"path":"D:\\GameAssets\\Harbor.zip"}` imports a folder/ZIP using `meta.import.json`. An optional `manifest` selects another file within that package. See [manifest format, ZIP upload, limits and retry semantics](collection-packages.md). |

Collection writes return a collection summary and scan counts. An import error is a tool result with `isError: true`; check it before consuming `structuredContent`. Use `get_collection` for ordered cover descriptors and `get_collection_cover` for image bytes.

## Import a whole-catalog ZIP

Use this flow only for [Asset Atlas whole-catalog share ZIPs](catalog-sharing.md). The same write opt-in makes these tools available, but a share ZIP is uploaded rather than read from an import root. Start the recipient's `serve` process with the same `GAME_DATABASE_DATA_DIR` as MCP. Use the actual Web listen URL (`GAME_DATABASE_ADDR`, default `127.0.0.1:4317`). MCP cannot export a whole-catalog share.

1. Call `start_catalog_share_import` with `{"filename":"shared.zip","size":12345}` (substitute the actual byte length). Save the returned `id`. The `upload` instructions give the HTTP method, relative path, headers and maximum chunk size. Send the ZIP bytes by HTTP; do not send Base64, a file path or a source URL as tool arguments.
2. Call `get_catalog_share_import` with `{"job_id":"<id>"}`. Resume interrupted uploads from the returned `offset`. Poll the same job after upload for validation, errors and the import preview. Jobs survive disconnect and service restart.
3. If the task is `awaiting_confirmation`, show the preview and obtain the operator's approval. Call `confirm_catalog_share_import` with `job_id` and the current `preview_revision`. Poll for `succeeded`, `already_imported` or `failed`. If a fresh `awaiting_confirmation` preview arrives, obtain approval again. No confirmation is needed when the package was already imported.

## Search Example

Pass these `arguments` to `search_assets`:

```json
{"query":{"kinds":["texture"],"min_rating":4,"tags_all":["environment:coast"],"include_descendants":true},"limit":10}
```

The `query` object accepts `q`, `kinds`, `tags_all`, `tags_any`, `tags_not`, `include_descendants`, `min_rating`, `favorite`, `collection`, and `collection_id`. See [catalog search](catalog-search.md) for expression and tag matching. Pass `limit`, `cursor`, and `sort` outside `query`. `search_assets` and `list_projects` default to 48 items per page and accept `limit` values from 1 to 200. To fetch the next page, keep the query and sort unchanged and pass `next_cursor` as `cursor`. If you provide `limit`, it must match the previous page. A `null` cursor means there is no next page.

To find a collection, pass `{"q":"Harbor","tag":"coast"}` to `list_collections`. Call `get_collection`, then pass an ID from its `covers` array to `get_collection_cover`. Ordinary query results appear as JSON text in `content`. Object results also include `structuredContent`; cover reads return an image content block instead.

See [mcp.rs](../../backend/src/mcp.rs) for tool definitions and the cover retrieval test.
