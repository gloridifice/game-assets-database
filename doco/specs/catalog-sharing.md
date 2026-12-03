# Whole-catalog ZIP sharing

In **设置 → 整库分享**, choose **导出 ZIP**, then download it when the task completes. Send the ZIP to the recipient. They can choose **导入 ZIP** in their own Asset Atlas or start a [write-enabled MCP import](asset-query-mcp.md#import-a-whole-catalog-zip). Neither needs the sender's instance, data directory or files. This is separate from [one-collection packages](collection-packages.md), metadata export and SQLite backup/restore.

## What the ZIP contains

The root `catalog-share.json` identifies `asset-atlas-catalog-share` version 1 and an immutable package ID. It describes every active collection and asset, including empty collections and uncollected assets. It retains asset fields, tags and aliases, ordered collection covers, collection membership, file roles, project and asset relationships, license statements and source URLs. Stored attribution is text, not an author record; Asset Atlas has no separate author or list entities.

The ZIP includes registered original files and hand-authored model cover sidecars. It preserves their relative layout within each exported source group and does not fetch external links, scan new directories or rewrite references inside source files. Absolute or cross-source references embedded in an original may still require manual fixes. If a required registered original is missing, unreadable or has changed, export fails rather than silently dropping it. Relink or rescan before restarting the export.

The ZIP excludes Trash and references to its objects, sender filesystem paths, scan configuration, saved searches, caches and credentials. Thumbnails and GLB derivatives are generated locally. If an active asset inherited a license from a trashed collection, it keeps the portable terms as an override. A sender's purchase does not confer local rights.

## Review and import

Upload the file, wait for validation, then open **查看导入预览**. The preview shows record counts, naming conflicts, tag reuse and license handling. Only **确认入库** schedules a write. If conflicts changed after preview, the task returns to **待确认** with a new preview instead of applying changes you did not approve.

- Assets, collections and covers receive new local IDs. No existing asset is merged or overwritten, even if its name or bytes match. Shared memberships and links point to the new copies.
- Collection names in use, including names in Trash, get the first available suffix ` (2)`, ` (3)`, and so on. An identical tag can be reused; different tag definitions and colliding aliases get new names without changing the existing vocabulary. Renamed tag branches carry their descendants with them.
- Import the same ZIP again and the task reports **已导入**. A new export imports separately. The successful-import receipt outlives the uploaded ZIP.
- Corrupt or unsupported packages and missing files report an error. Failed imports do not leave partial records or registered originals. Imported originals live under `uploads/catalog-shares/` in the receiver's data directory. They are managed snapshots, not scan roots to be refreshed from the sender.

## Tasks and transfers

The task list survives refresh and server restarts. Completed uploads can be validated after the browser is closed or MCP disconnected. Interrupted background phases may restart with the same task ID. A pending preview is never confirmed by a restart, and a committed import is not repeated.

An interrupted upload can resume after selecting the same ZIP again; a closed browser does not keep sending bytes. The local HTTP API uses `POST /api/share/imports` with `{filename,size}` to allocate an ID and `GET /api/share/jobs/{id}` to read `offset`, state and results. Send raw `application/octet-stream` chunks of at most 8 MiB with `PUT /api/share/jobs/{id}/upload`, `Content-Length` and `Upload-Offset`. A successful chunk returns HTTP 204 and the next offset header; a mismatch returns 409 and the saved offset. After a network error, query the job for the offset rather than assuming a chunk arrived. The last accepted byte queues validation. `POST /api/share/jobs/{id}/confirm` accepts the current `preview_revision`.

Web downloads use standard HTTP byte ranges. Export ZIPs expire 24 hours after completion, a pending preview after 24 hours without confirmation, and a partial upload after 24 hours of inactivity. Cleanup removes temporary bytes, not task outcomes or successfully imported originals. Confirmed work does not expire mid-import.

Sharing is not a backup, restore, instance migration, sync or update mechanism. To back up a catalog that contains shared originals, preserve the managed upload directories as well as SQLite.
